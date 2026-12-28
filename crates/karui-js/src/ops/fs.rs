//! The file system ops behind `node:fs` (`js/node/fs.js`). Each exists twice: `fsX(...)` runs on
//! the JS thread with `std::fs`, and `fsXAsync(...)` runs the same code on Tokio's blocking pool
//! (`spawn_blocking`, which is what `tokio::fs` does for each call) and returns a Promise, so the
//! event loop never waits on the disk.
//!
//! JS validates and normalises the arguments first: paths are strings, `flags` and `mode` numbers
//! (`fs.constants` values), and a missing `position` is `null`. Errors are Node's system errors,
//! with the syscall Node names (`open`, `scandir`, `copyfile`, ...), the path as given and, for
//! two-path calls, `dest`.
//!
//! - Descriptors: `fsOpen(path, flags, mode)` -> fd, `fsClose(fd)`,
//!   `fsRead(fd, length, position)` -> bytes, `fsWrite(fd, data, position)` -> bytes written,
//!   `fsFstat(fd)`, `fsFtruncate(fd, len)`, `fsFsync(fd)`, `fsFdatasync(fd)`, `fsFchmod(fd, mode)`.
//!   Descriptors are the OS's on Unix (so 0, 1 and 2 work too) and a table's on Windows.
//! - Whole files: `fsReadFile(pathOrFd, flags, encoding)` -> bytes, or a string when `encoding`
//!   is one `text::decode` knows; `fsWriteFile(pathOrFd, data, flags, mode)`, where `data` is
//!   bytes or a string written as UTF-8.
//! - Metadata: `fsStat(path)`, `fsLstat(path)` -> the 14 numbers of a `Stats`, in Node's field
//!   order; `fsStatfs(path)` -> the 8 of a `StatFs`; `fsAccess(path, mode)`, `fsChmod(path, mode)`, `fsUtimes(path, atime, mtime)`
//!   (seconds).
//! - Directories: `fsMkdir(path, recursive, mode, errorPath?)` -> the first directory made
//!   (recursive) or undefined, `fsMkdtemp(prefix)`, `fsReaddir(path, withFileTypes, recursive,
//!   followLinks)` -> `[[dir, name, type], ...]` (`dir` relative to `path`, `''` at the top;
//!   `type` a `UV_DIRENT_*`; `followLinks`: recursive listing also descends into links to
//!   directories, which names always do), `fsRmdir(path)`, `fsRm(path, recursive, force, maxRetries, retryDelay)`.
//! - Names: `fsRename(from, to)`, `fsCopyFile(src, dest, mode)`, `fsRealpath(path)`,
//!   `fsSymlink(target, path, type)`, `fsReadlink(path)`, `fsUnlink(path)`, `fsLink(from, to)`,
//!   `fsTruncate(path, len)`.
//! - `fsConstants()`: the platform's `fs.constants`.

use std::collections::BTreeMap;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::mem::ManuallyDrop;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{LocalBoxFuture, OpError, OpRegistry, OpState, OpValue};

type FsOp = fn(&mut Args) -> Result<OpValue, OpError>;

pub(super) fn register(registry: &mut OpRegistry) {
    macro_rules! ops {
        ($($sync:literal $async_:literal $f:ident;)*) => {$(
            registry.sync($sync, |_: &mut OpState, args: Vec<OpValue>| $f(&mut Args::new(args)));
            registry.async_op($async_, |_, args: Vec<OpValue>| blocking(args, $f));
        )*};
    }
    ops! {
        "fsOpen" "fsOpenAsync" open;
        "fsClose" "fsCloseAsync" close;
        "fsRead" "fsReadAsync" read;
        "fsWrite" "fsWriteAsync" write;
        "fsFstat" "fsFstatAsync" fstat;
        "fsFtruncate" "fsFtruncateAsync" ftruncate;
        "fsFsync" "fsFsyncAsync" fsync;
        "fsFdatasync" "fsFdatasyncAsync" fdatasync;
        "fsFchmod" "fsFchmodAsync" fchmod;
        "fsReadFile" "fsReadFileAsync" read_file;
        "fsWriteFile" "fsWriteFileAsync" write_file;
        "fsStat" "fsStatAsync" stat;
        "fsLstat" "fsLstatAsync" lstat;
        "fsStatfs" "fsStatfsAsync" statfs;
        "fsAccess" "fsAccessAsync" access;
        "fsChmod" "fsChmodAsync" chmod;
        "fsUtimes" "fsUtimesAsync" utimes;
        "fsMkdir" "fsMkdirAsync" mkdir;
        "fsMkdtemp" "fsMkdtempAsync" mkdtemp;
        "fsReaddir" "fsReaddirAsync" readdir;
        "fsRmdir" "fsRmdirAsync" rmdir;
        "fsRm" "fsRmAsync" rm;
        "fsRename" "fsRenameAsync" rename;
        "fsCopyFile" "fsCopyFileAsync" copy_file;
        "fsRealpath" "fsRealpathAsync" realpath;
        "fsSymlink" "fsSymlinkAsync" symlink;
        "fsReadlink" "fsReadlinkAsync" readlink;
        "fsUnlink" "fsUnlinkAsync" unlink;
        "fsLink" "fsLinkAsync" link;
        "fsTruncate" "fsTruncateAsync" truncate;
    }
    registry.sync("fsConstants", |_, _| Ok(constants()));
}

/// Runs `f` on Tokio's blocking pool.
fn blocking(args: Vec<OpValue>, f: FsOp) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
    let task = tokio::task::spawn_blocking(move || f(&mut Args::new(args)));
    Box::pin(async move {
        task.await.unwrap_or_else(|e| {
            Err(OpError {
                message: format!("internal error in an fs op: {e}"),
                ..OpError::default()
            })
        })
    })
}

/// The arguments, taken in order.
struct Args(std::vec::IntoIter<OpValue>);

impl Args {
    fn new(args: Vec<OpValue>) -> Args {
        Args(args.into_iter())
    }

    fn next(&mut self) -> OpValue {
        self.0.next().unwrap_or(OpValue::Undefined)
    }

    fn path(&mut self) -> Result<PathBuf, OpError> {
        match self.next() {
            OpValue::String(s) => Ok(PathBuf::from(s)),
            _ => Err(bad_arg("a path string")),
        }
    }

    fn string(&mut self) -> Option<String> {
        match self.next() {
            OpValue::String(s) => Some(s),
            _ => None,
        }
    }

    fn number(&mut self) -> Result<f64, OpError> {
        match self.next() {
            OpValue::Number(n) => Ok(n),
            _ => Err(bad_arg("a number")),
        }
    }

    fn int(&mut self) -> Result<i64, OpError> {
        self.number().map(|n| n as i64)
    }

    /// An integer, or `None` for `null`/`undefined`. Not a cast of any other number: NaN would be
    /// a file's start.
    fn opt_int(&mut self) -> Result<Option<i64>, OpError> {
        match self.next() {
            OpValue::Number(n) if n.fract() == 0.0 && n.abs() < i64::MAX as f64 => Ok(Some(n as i64)),
            OpValue::Null | OpValue::Undefined => Ok(None),
            _ => Err(bad_arg("an integer or null")),
        }
    }

    fn bool(&mut self) -> bool {
        matches!(self.next(), OpValue::Bool(true))
    }

    fn fd(&mut self) -> Result<i32, OpError> {
        self.int().map(|n| n as i32)
    }
}

fn bad_arg(what: &str) -> OpError {
    OpError::with_code("ERR_INVALID_ARG_TYPE", format!("fs op: expected {what}"))
}

fn sys(err: io::Error, syscall: &str, path: &Path) -> OpError {
    OpError::from_io(&err, syscall, Some(path))
}

fn sys_dest(err: io::Error, syscall: &str, path: &Path, dest: &Path) -> OpError {
    OpError {
        dest: Some(dest.to_string_lossy().into_owned()),
        ..sys(err, syscall, path)
    }
}

fn sys_fd(err: io::Error, syscall: &str) -> OpError {
    OpError::from_io(&err, syscall, None)
}

fn path_value(path: &Path) -> OpValue {
    OpValue::String(path.to_string_lossy().into_owned())
}

// --- Descriptors -------------------------------------------------------------------------------

/// An open file. Descriptors this process did not open through `fsOpen` (0, 1, 2, inherited ones)
/// are borrowed: dropping them leaves the descriptor open.
struct Fd {
    file: ManuallyDrop<File>,
    owned: bool,
}

impl Deref for Fd {
    type Target = File;
    fn deref(&self) -> &File {
        &self.file
    }
}

impl Drop for Fd {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: dropped once, here.
            unsafe { ManuallyDrop::drop(&mut self.file) }
        }
    }
}

struct FdTable {
    files: BTreeMap<i32, Arc<Fd>>,
    #[cfg(windows)]
    next: i32,
}

static FDS: Mutex<FdTable> = Mutex::new(FdTable {
    files: BTreeMap::new(),
    #[cfg(windows)]
    next: 3,
});

fn fds() -> std::sync::MutexGuard<'static, FdTable> {
    FDS.lock().unwrap_or_else(|e| e.into_inner())
}

fn add_fd(file: File) -> i32 {
    let mut table = fds();
    #[cfg(unix)]
    let fd = std::os::unix::io::AsRawFd::as_raw_fd(&file);
    #[cfg(windows)]
    let fd = {
        let fd = table.next;
        table.next += 1;
        fd
    };
    table.files.insert(
        fd,
        Arc::new(Fd {
            file: ManuallyDrop::new(file),
            owned: true,
        }),
    );
    fd
}

fn bad_fd() -> io::Error {
    #[cfg(unix)]
    return io::Error::from_raw_os_error(libc::EBADF);
    #[cfg(windows)]
    return io::Error::from_raw_os_error(6); // ERROR_INVALID_HANDLE
}

fn get_fd(fd: i32, syscall: &str) -> Result<Arc<Fd>, OpError> {
    if let Some(file) = fds().files.get(&fd) {
        return Ok(file.clone());
    }
    borrowed_fd(fd).ok_or_else(|| sys_fd(bad_fd(), syscall))
}

#[cfg(unix)]
fn borrowed_fd(fd: i32) -> Option<Arc<Fd>> {
    use std::os::unix::io::FromRawFd;
    if fd < 0 {
        return None;
    }
    // SAFETY: never closed (not owned); a descriptor that is not open fails with EBADF.
    let file = unsafe { File::from_raw_fd(fd) };
    Some(Arc::new(Fd {
        file: ManuallyDrop::new(file),
        owned: false,
    }))
}

#[cfg(windows)]
fn borrowed_fd(fd: i32) -> Option<Arc<Fd>> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    let which = match fd {
        0 => STD_INPUT_HANDLE,
        1 => STD_OUTPUT_HANDLE,
        2 => STD_ERROR_HANDLE,
        _ => return None,
    };
    // SAFETY: GetStdHandle has no preconditions; the handle is never closed (not owned).
    let handle = unsafe { GetStdHandle(which) };
    if handle.is_null() || handle as isize == -1 {
        return None;
    }
    let file = unsafe { File::from_raw_handle(handle) };
    Some(Arc::new(Fd {
        file: ManuallyDrop::new(file),
        owned: false,
    }))
}

/// Opens `path` with Node's numeric `flags` (`fs.constants.O_*`) and `mode`.
#[cfg(unix)]
fn open_path(path: &Path, flags: i64, mode: i64) -> io::Result<File> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::FromRawFd;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    // SAFETY: a valid NUL-terminated path; the returned descriptor is owned by the File.
    let fd = unsafe {
        libc::open(
            c_path.as_ptr(),
            flags as libc::c_int | libc::O_CLOEXEC,
            mode as libc::c_uint,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

#[cfg(windows)]
fn open_path(path: &Path, flags: i64, mode: i64) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const O_WRONLY: i64 = 1;
    const O_RDWR: i64 = 2;
    const O_APPEND: i64 = 8;
    const O_CREAT: i64 = 0x100;
    const O_TRUNC: i64 = 0x200;
    const O_EXCL: i64 = 0x400;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_ATTRIBUTE_READONLY: u32 = 1;
    let mut options = OpenOptions::new();
    match flags & 3 {
        O_WRONLY => options.write(true),
        O_RDWR => options.read(true).write(true),
        _ => options.read(true),
    };
    if flags & O_APPEND != 0 {
        options.append(true);
    }
    if flags & O_CREAT != 0 {
        if flags & O_EXCL != 0 {
            options.create_new(true);
        } else {
            options.create(true);
        }
        // libuv: a new file without the owner's write bit is read-only.
        if mode & 0o200 == 0 {
            options.attributes(FILE_ATTRIBUTE_READONLY);
        }
    }
    if flags & O_TRUNC != 0 {
        options.truncate(true);
    }
    // Lets a directory be opened, as libuv does (reading it then fails with EISDIR).
    options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    options.open(path)
}

fn open(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    let flags = args.int()?;
    let mode = args.int()?;
    let file = open_path(&path, flags, mode).map_err(|e| sys(e, "open", &path))?;
    Ok(OpValue::Number(add_fd(file).into()))
}

fn close(args: &mut Args) -> Result<OpValue, OpError> {
    let fd = args.fd()?;
    if fds().files.remove(&fd).is_some() {
        return Ok(OpValue::Undefined);
    }
    #[cfg(unix)]
    {
        // A descriptor fsOpen did not make (inherited, or already closed).
        // SAFETY: closing a descriptor number has no memory-safety preconditions.
        if unsafe { libc::close(fd) } == 0 {
            return Ok(OpValue::Undefined);
        }
        Err(sys_fd(io::Error::last_os_error(), "close"))
    }
    #[cfg(windows)]
    Err(sys_fd(bad_fd(), "close"))
}

#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], position: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buf, position)
}

/// Runs a positional read or write and puts the file position back, as libuv does on Windows
/// (`seek_read`/`seek_write` move it; `pread`/`pwrite` do not).
#[cfg(windows)]
fn keeping_position<T>(file: &File, f: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    use std::io::{Seek, SeekFrom};
    let mut handle = file;
    let saved = handle.stream_position();
    let result = f();
    if let Ok(saved) = saved {
        handle.seek(SeekFrom::Start(saved))?;
    }
    result
}

#[cfg(windows)]
fn read_at(file: &File, buf: &mut [u8], position: u64) -> io::Result<usize> {
    keeping_position(file, || {
        std::os::windows::fs::FileExt::seek_read(file, buf, position)
    })
}

#[cfg(unix)]
fn write_at(file: &File, buf: &[u8], position: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::write_at(file, buf, position)
}

#[cfg(windows)]
fn write_at(file: &File, buf: &[u8], position: u64) -> io::Result<usize> {
    keeping_position(file, || {
        std::os::windows::fs::FileExt::seek_write(file, buf, position)
    })
}

/// Windows denies access to a descriptor that wasn't opened for a read or write. libuv says, as other
/// systems do, that it is a bad one (EBADF).
fn not_open_for_it(error: io::Error) -> io::Error {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_FLAGS};
        if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
            return io::Error::from_raw_os_error(ERROR_INVALID_FLAGS as i32);
        }
    }
    error
}

fn read(args: &mut Args) -> Result<OpValue, OpError> {
    let file = get_fd(args.fd()?, "read")?;
    let length = args.int()?.max(0) as usize;
    let position = args.opt_int()?.filter(|&p| p >= 0);
    let mut buf = vec![0; length];
    let n = match position {
        Some(position) => read_at(&file, &mut buf, position as u64),
        None => (&**file).read(&mut buf),
    }
    .map_err(|e| sys_fd(not_open_for_it(e), "read"))?;
    buf.truncate(n);
    Ok(OpValue::Bytes(buf))
}

fn data_bytes(value: OpValue) -> Result<Vec<u8>, OpError> {
    match value {
        OpValue::Bytes(bytes) => Ok(bytes),
        OpValue::String(text) => Ok(text.into_bytes()),
        _ => Err(bad_arg("bytes or a string")),
    }
}

fn write(args: &mut Args) -> Result<OpValue, OpError> {
    let file = get_fd(args.fd()?, "write")?;
    let data = data_bytes(args.next())?;
    let position = args.opt_int()?.filter(|&p| p >= 0);
    let n = match position {
        Some(position) => write_at(&file, &data, position as u64),
        None => (&**file).write(&data),
    }
    .map_err(|e| sys_fd(not_open_for_it(e), "write"))?;
    Ok(OpValue::Number(n as f64))
}

fn fstat(args: &mut Args) -> Result<OpValue, OpError> {
    let file = get_fd(args.fd()?, "fstat")?;
    file_stats(&file).map_err(|e| sys_fd(e, "fstat"))
}

fn ftruncate(args: &mut Args) -> Result<OpValue, OpError> {
    let file = get_fd(args.fd()?, "ftruncate")?;
    let len = args.int()?.max(0) as u64;
    file.set_len(len).map_err(|e| sys_fd(e, "ftruncate"))?;
    Ok(OpValue::Undefined)
}

fn fsync(args: &mut Args) -> Result<OpValue, OpError> {
    let file = get_fd(args.fd()?, "fsync")?;
    file.sync_all().map_err(|e| sys_fd(e, "fsync"))?;
    Ok(OpValue::Undefined)
}

fn fdatasync(args: &mut Args) -> Result<OpValue, OpError> {
    let file = get_fd(args.fd()?, "fdatasync")?;
    file.sync_data().map_err(|e| sys_fd(e, "fdatasync"))?;
    Ok(OpValue::Undefined)
}

fn fchmod(args: &mut Args) -> Result<OpValue, OpError> {
    let file = get_fd(args.fd()?, "fchmod")?;
    let mode = args.int()?;
    let changed = file.metadata().and_then(|meta| file.set_permissions(with_mode(meta.permissions(), mode)));
    changed.map_err(|e| sys_fd(e, "fchmod"))?;
    Ok(OpValue::Undefined)
}

// --- Whole files -------------------------------------------------------------------------------

/// The open file a path-or-fd argument names, and whether it was opened here.
enum Target {
    Path(PathBuf),
    Fd(i32),
}

fn target(args: &mut Args) -> Result<Target, OpError> {
    match args.next() {
        OpValue::String(path) => Ok(Target::Path(path.into())),
        OpValue::Number(fd) => Ok(Target::Fd(fd as i32)),
        _ => Err(bad_arg("a path or a file descriptor")),
    }
}

fn open_target(target: &Target, flags: i64, mode: i64) -> Result<Arc<Fd>, OpError> {
    match target {
        Target::Path(path) => {
            let file = open_path(path, flags, mode).map_err(|e| sys(e, "open", path))?;
            Ok(Arc::new(Fd {
                file: ManuallyDrop::new(file),
                owned: true,
            }))
        }
        Target::Fd(fd) => get_fd(*fd, "read"),
    }
}

fn read_file(args: &mut Args) -> Result<OpValue, OpError> {
    let target = target(args)?;
    let flags = args.int()?;
    let encoding = args.string();
    let file = open_target(&target, flags, 0o666)?;
    let size = file.metadata().map(|m| m.len() as usize).unwrap_or(0);
    let mut bytes = Vec::with_capacity(size);
    (&**file)
        .read_to_end(&mut bytes)
        .map_err(|e| sys_fd(e, "read"))?;
    Ok(match encoding.as_deref() {
        None => OpValue::Bytes(bytes),
        Some("utf8") => OpValue::String(
            String::from_utf8(bytes)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
        ),
        Some(encoding) => OpValue::String(super::text::decode(&bytes, encoding)?),
    })
}

fn write_file(args: &mut Args) -> Result<OpValue, OpError> {
    let target = target(args)?;
    let data = data_bytes(args.next())?;
    let flags = args.int()?;
    let mode = args.int()?;
    let file = match &target {
        Target::Fd(fd) => get_fd(*fd, "write")?,
        _ => open_target(&target, flags, mode)?,
    };
    (&**file).write_all(&data).map_err(|e| sys_fd(e, "write"))?;
    Ok(OpValue::Undefined)
}

// --- Metadata ----------------------------------------------------------------------------------

/// Node's `sec * 1e3 + nsec / 1e6`.
fn ms(sec: i64, nsec: i64) -> f64 {
    sec as f64 * 1e3 + nsec as f64 / 1e6
}

fn system_time_ms(time: SystemTime) -> f64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(d) => ms(d.as_secs() as i64, d.subsec_nanos().into()),
        Err(e) => {
            let ns = -(e.duration().as_nanos() as i128);
            ms(
                ns.div_euclid(1_000_000_000) as i64,
                ns.rem_euclid(1_000_000_000) as i64,
            )
        }
    }
}

fn stats_value(fields: [f64; 14]) -> OpValue {
    OpValue::Array(fields.into_iter().map(OpValue::Number).collect())
}

/// `[dev, mode, nlink, uid, gid, rdev, blksize, ino, size, blocks, atimeMs, mtimeMs, ctimeMs,
/// birthtimeMs]`.
#[cfg(unix)]
fn stats_of(meta: &Metadata) -> OpValue {
    use std::os::unix::fs::MetadataExt;
    let ctime = ms(meta.ctime(), meta.ctime_nsec());
    stats_value([
        meta.dev() as f64,
        meta.mode() as f64,
        meta.nlink() as f64,
        meta.uid() as f64,
        meta.gid() as f64,
        meta.rdev() as f64,
        meta.blksize() as f64,
        meta.ino() as f64,
        meta.size() as f64,
        meta.blocks() as f64,
        ms(meta.atime(), meta.atime_nsec()),
        ms(meta.mtime(), meta.mtime_nsec()),
        ctime,
        // Without a birth time (no statx), libuv reports the change time.
        meta.created().map(system_time_ms).unwrap_or(ctime),
    ])
}

#[cfg(unix)]
fn stat_path(path: &Path, follow: bool) -> io::Result<OpValue> {
    let meta = if follow {
        fs::metadata(path)
    } else {
        fs::symlink_metadata(path)
    }?;
    Ok(stats_of(&meta))
}

#[cfg(unix)]
fn file_stats(file: &File) -> io::Result<OpValue> {
    Ok(stats_of(&file.metadata()?))
}

#[cfg(windows)]
fn stat_path(path: &Path, follow: bool) -> io::Result<OpValue> {
    win::stat_path(path, follow)
}

#[cfg(windows)]
fn file_stats(file: &File) -> io::Result<OpValue> {
    win::stats_of(file, false)
}

fn stat(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    stat_path(&path, true).map_err(|e| sys(e, "stat", &path))
}

fn lstat(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    stat_path(&path, false).map_err(|e| sys(e, "lstat", &path))
}

fn statfs(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    let fields = statfs_path(&path).map_err(|e| sys(e, "statfs", &path))?;
    Ok(OpValue::Array(fields.into_iter().map(OpValue::Number).collect()))
}

/// `[type, bsize, frsize, blocks, bfree, bavail, files, ffree]`.
#[cfg(unix)]
fn statfs_path(path: &Path) -> io::Result<[f64; 8]> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let mut out = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the path ends with a NUL, and `out` has room for what is written.
    if unsafe { libc::statfs(path.as_ptr(), out.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call succeeded, so it is filled in.
    let s = unsafe { out.assume_init() };
    #[cfg(target_os = "linux")]
    let frsize = s.f_frsize as f64;
    #[cfg(not(target_os = "linux"))]
    let frsize = s.f_bsize as f64;
    Ok([
        s.f_type as f64,
        s.f_bsize as f64,
        frsize,
        s.f_blocks as f64,
        s.f_bfree as f64,
        s.f_bavail as f64,
        s.f_files as f64,
        s.f_ffree as f64,
    ])
}

#[cfg(windows)]
fn statfs_path(path: &Path) -> io::Result<[f64; 8]> {
    win::statfs_path(path)
}

fn access(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    let mode = args.int()?;
    access_path(&path, mode).map_err(|e| sys(e, "access", &path))?;
    Ok(OpValue::Undefined)
}

#[cfg(unix)]
fn access_path(path: &Path, mode: i64) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    // SAFETY: a valid NUL-terminated path.
    if unsafe { libc::access(c_path.as_ptr(), mode as libc::c_int) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// libuv: the file must exist; `W_OK` fails on a read-only file; `R_OK` and `X_OK` always pass.
#[cfg(windows)]
fn access_path(path: &Path, mode: i64) -> io::Result<()> {
    let meta = fs::metadata(path)?;
    if mode & 2 != 0 && meta.permissions().readonly() && !meta.is_dir() {
        return Err(io::Error::from_raw_os_error(5)); // ERROR_ACCESS_DENIED: EPERM
    }
    Ok(())
}

fn chmod(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    let mode = args.int()?;
    chmod_path(&path, mode).map_err(|e| sys(e, "chmod", &path))?;
    Ok(OpValue::Undefined)
}

fn chmod_path(path: &Path, mode: i64) -> io::Result<()> {
    fs::set_permissions(path, with_mode(fs::metadata(path)?.permissions(), mode))
}

#[cfg(unix)]
fn with_mode(_: fs::Permissions, mode: i64) -> fs::Permissions {
    use std::os::unix::fs::PermissionsExt;
    fs::Permissions::from_mode(mode as u32 & 0o7777)
}

/// As libuv: only the owner's write bit counts, and it clears or sets the read-only attribute.
#[cfg(windows)]
fn with_mode(mut permissions: fs::Permissions, mode: i64) -> fs::Permissions {
    permissions.set_readonly(mode & 0o200 == 0);
    permissions
}

fn utimes(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    let atime = args.number()?;
    let mtime = args.number()?;
    set_times(&path, atime, mtime).map_err(|e| sys(e, "utime", &path))?;
    Ok(OpValue::Undefined)
}

#[cfg(unix)]
fn set_times(path: &Path, atime: f64, mtime: f64) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    fn timespec(seconds: f64) -> libc::timespec {
        let sec = seconds.floor();
        libc::timespec {
            tv_sec: sec as libc::time_t,
            tv_nsec: ((seconds - sec) * 1e9) as _,
        }
    }
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    let times = [timespec(atime), timespec(mtime)];
    // SAFETY: a valid NUL-terminated path and two timespecs.
    if unsafe { libc::utimensat(libc::AT_FDCWD, c_path.as_ptr(), times.as_ptr(), 0) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
fn set_times(path: &Path, atime: f64, mtime: f64) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    fn system_time(seconds: f64) -> SystemTime {
        if seconds >= 0.0 {
            UNIX_EPOCH + Duration::from_secs_f64(seconds)
        } else {
            UNIX_EPOCH - Duration::from_secs_f64(-seconds)
        }
    }
    let file = OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    file.set_times(
        fs::FileTimes::new()
            .set_accessed(system_time(atime))
            .set_modified(system_time(mtime)),
    )
}

// --- Directories -------------------------------------------------------------------------------

fn dir_builder(mode: i64) -> fs::DirBuilder {
    #[allow(unused_mut)]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, mode as u32 & 0o7777);
    #[cfg(not(unix))]
    let _ = mode;
    builder
}

fn mkdir(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    let recursive = args.bool();
    let mode = args.int()?;
    // The path errors name, when it is not `path` (on Windows `path` is namespaced).
    let error_path = args.string().map_or_else(|| path.clone(), PathBuf::from);
    let builder = dir_builder(mode);
    if !recursive {
        builder
            .create(&path)
            .map_err(|e| sys(e, "mkdir", &error_path))?;
        return Ok(OpValue::Undefined);
    }
    // The missing directories, deepest first, found by walking up the path as written (as Node
    // does, so `a/../b` makes `a`).
    let mut missing = Vec::new();
    let mut current = path.as_path();
    loop {
        match fs::metadata(current) {
            Ok(meta) if meta.is_dir() => break,
            Ok(_) => {
                let kind = if current == path {
                    io::ErrorKind::AlreadyExists
                } else {
                    io::ErrorKind::NotADirectory
                };
                return Err(sys(kind.into(), "mkdir", &error_path));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                missing.push(current);
                match current.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() => current = parent,
                    _ => break,
                }
            }
            Err(e) => return Err(sys(e, "mkdir", &error_path)),
        }
    }
    let mut first = None;
    for dir in missing.into_iter().rev() {
        match builder.create(dir) {
            Ok(()) => {
                first.get_or_insert(dir);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && dir.is_dir() => {}
            Err(e) => return Err(sys(e, "mkdir", &error_path)),
        }
    }
    Ok(first.map_or(OpValue::Undefined, path_value))
}

fn mkdtemp(args: &mut Args) -> Result<OpValue, OpError> {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let prefix = args.string().ok_or_else(|| bad_arg("a prefix string"))?;
    let builder = dir_builder(0o700);
    let mut last = io::Error::from(io::ErrorKind::AlreadyExists);
    for _ in 0..100 {
        let mut random = [0u8; 6];
        getrandom::fill(&mut random).map_err(|e| OpError {
            message: format!("mkdtemp: no randomness: {e}"),
            ..OpError::default()
        })?;
        let suffix: String = random
            .iter()
            .map(|b| CHARS[usize::from(*b) % CHARS.len()] as char)
            .collect();
        let path = PathBuf::from(format!("{prefix}{suffix}"));
        match builder.create(&path) {
            Ok(()) => return Ok(path_value(&path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = e,
            Err(e) => {
                last = e;
                break;
            }
        }
    }
    Err(sys(last, "mkdtemp", Path::new(&format!("{prefix}XXXXXX"))))
}

/// libuv's `UV_DIRENT_*` for a directory entry's type (not following links).
fn dirent_type(file_type: fs::FileType) -> u8 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        if file_type.is_fifo() {
            return 4;
        }
        if file_type.is_socket() {
            return 5;
        }
        if file_type.is_char_device() {
            return 6;
        }
        if file_type.is_block_device() {
            return 7;
        }
    }
    if file_type.is_symlink() {
        3
    } else if file_type.is_dir() {
        2
    } else if file_type.is_file() {
        1
    } else {
        0
    }
}

const DIRENT_DIR: u8 = 2;
const DIRENT_LINK: u8 = 3;

fn readdir(args: &mut Args) -> Result<OpValue, OpError> {
    let base = args.path()?;
    let with_types = args.bool();
    let recursive = args.bool();
    let follow_links = args.bool() || !with_types;
    let mut out = Vec::new();
    // Node's order: the whole of each directory, then its subdirectories in that order.
    let mut queue = vec![PathBuf::new()];
    let mut i = 0;
    while i < queue.len() {
        let rel = queue[i].clone();
        i += 1;
        let dir = if rel.as_os_str().is_empty() {
            base.clone()
        } else {
            base.join(&rel)
        };
        let mut entries = Vec::new();
        for entry in fs::read_dir(&dir).map_err(|e| sys(scandir_error(e, &dir), "scandir", &dir))? {
            let entry = entry.map_err(|e| sys(e, "scandir", &dir))?;
            let kind = entry.file_type().map(dirent_type).unwrap_or(0);
            entries.push((entry.file_name(), kind));
        }
        // libuv's scandir sorts names bytewise on Unix; Windows keeps the file system's order.
        #[cfg(unix)]
        entries.sort();
        let rel_text = rel.to_string_lossy().into_owned();
        for (name, kind) in entries {
            if recursive {
                // Node's sync and callback forms descend into links to directories; its
                // fs.promises.readdir with withFileTypes does not.
                let descend = kind == DIRENT_DIR
                    || (follow_links && kind == DIRENT_LINK && dir.join(&name).is_dir());
                if descend {
                    queue.push(rel.join(&name));
                }
            }
            out.push(OpValue::Array(vec![
                OpValue::String(rel_text.clone()),
                OpValue::String(name.to_string_lossy().into_owned()),
                OpValue::Number(kind.into()),
            ]));
        }
    }
    Ok(OpValue::Array(out))
}

fn rmdir(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    fs::remove_dir(&path).map_err(|e| sys(e, "rmdir", &path))?;
    Ok(OpValue::Undefined)
}

/// Removes a file or a link. On Windows a link to a directory is removed as a directory.
fn remove_entry(path: &Path, meta: &Metadata) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
        if meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0 {
            return fs::remove_dir(path);
        }
    }
    #[cfg(not(windows))]
    let _ = meta;
    fs::remove_file(path)
}

fn rm(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    let recursive = args.bool();
    let force = args.bool();
    let max_retries = args.int()?.max(0);
    let retry_delay = args.int()?.max(0) as u64;
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if force && e.kind() == io::ErrorKind::NotFound => return Ok(OpValue::Undefined),
        Err(e) => return Err(sys(e, "lstat", &path)),
    };
    if meta.is_dir() && !recursive {
        // JS turns this into Node's SystemError ERR_FS_EISDIR.
        return Err(OpError {
            code: Some("ERR_FS_EISDIR".into()),
            errno: Some(21),
            syscall: Some("rm".into()),
            path: Some(path.to_string_lossy().into_owned()),
            dest: None,
            message: "is a directory".into(),
        });
    }
    // Node's rimraf retries these, waiting `retryDelay` ms longer each time.
    const RETRY: &[&str] = &["EBUSY", "EMFILE", "ENFILE", "ENOTEMPTY", "EPERM"];
    let mut attempt = 0;
    loop {
        let result = if meta.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            remove_entry(&path, &meta)
        };
        let err = match result {
            Ok(()) => return Ok(OpValue::Undefined),
            Err(e) if force && e.kind() == io::ErrorKind::NotFound => {
                return Ok(OpValue::Undefined)
            }
            Err(e) => sys(e, "rm", &path),
        };
        let retryable = err.code.as_deref().is_some_and(|c| RETRY.contains(&c));
        if !retryable || attempt >= max_retries {
            return Err(err);
        }
        attempt += 1;
        std::thread::sleep(Duration::from_millis(retry_delay * attempt as u64));
    }
}

// --- Names -------------------------------------------------------------------------------------

fn rename(args: &mut Args) -> Result<OpValue, OpError> {
    let from = args.path()?;
    let to = args.path()?;
    fs::rename(&from, &to).map_err(|e| sys_dest(e, "rename", &from, &to))?;
    Ok(OpValue::Undefined)
}

fn copy_file(args: &mut Args) -> Result<OpValue, OpError> {
    const COPYFILE_EXCL: i64 = 1;
    let src = args.path()?;
    let dest = args.path()?;
    let mode = args.int()?;
    if mode & COPYFILE_EXCL != 0 && fs::symlink_metadata(&dest).is_ok() {
        return Err(sys_dest(
            io::ErrorKind::AlreadyExists.into(),
            "copyfile",
            &src,
            &dest,
        ));
    }
    fs::copy(&src, &dest).map_err(|e| sys_dest(e, "copyfile", &src, &dest))?;
    Ok(OpValue::Undefined)
}

/// Windows' `canonicalize` returns `\\?\C:\x` or `\\?\UNC\server\share\x`; Node's realpath gives
/// `C:\x` and `\\server\share\x`.
pub fn without_verbatim_prefix(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// `realpath(path)`: the OS's canonical path (realpath.native and fs.promises.realpath; the other
/// forms are Node's JS walk in internal/fs/utils.js).
fn realpath(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    let real = fs::canonicalize(&path).map_err(|e| sys(e, "realpath", &path))?;
    Ok(path_value(&without_verbatim_prefix(&real)))
}

fn symlink(args: &mut Args) -> Result<OpValue, OpError> {
    let target = args.path()?;
    let path = args.path()?;
    let kind = args.string();
    make_symlink(&target, &path, kind.as_deref())
        .map_err(|e| sys_dest(e, "symlink", &target, &path))?;
    Ok(OpValue::Undefined)
}

#[cfg(unix)]
fn make_symlink(target: &Path, path: &Path, _kind: Option<&str>) -> io::Result<()> {
    std::os::unix::fs::symlink(target, path)
}

#[cfg(windows)]
fn make_symlink(target: &Path, path: &Path, kind: Option<&str>) -> io::Result<()> {
    match kind {
        Some("dir") => std::os::windows::fs::symlink_dir(long_symlink_target(target)?, path),
        Some("junction") => win::junction(target, path),
        _ => std::os::windows::fs::symlink_file(long_symlink_target(target)?, path),
    }
}

/// std passes a symlink's target to CreateSymbolicLinkW as given, which rejects an absolute
/// target of MAX_PATH (260) characters or more unless the process is long-path aware (Node's
/// manifest says it is). Such a target is given in its `\\?\` form instead; readlink strips it.
#[cfg(windows)]
fn long_symlink_target(target: &Path) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStrExt;
    const MAX_PATH: usize = 260;
    let text = target.as_os_str();
    if text.encode_wide().count() < MAX_PATH || !target.is_absolute() {
        return Ok(target.to_path_buf());
    }
    // `\\?\` paths are not normalised by Windows, so normalise first (slashes, `.`, `..`).
    let full = std::path::absolute(target)?;
    let full_text = full.to_string_lossy();
    if full_text.starts_with(r"\\?\") {
        return Ok(full);
    }
    Ok(match full_text.strip_prefix(r"\\") {
        Some(unc) => PathBuf::from(format!(r"\\?\UNC\{unc}")),
        None => PathBuf::from(format!(r"\\?\{full_text}")),
    })
}

fn readlink(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    let target = fs::read_link(&path).map_err(|e| sys(readlink_error(e), "readlink", &path))?;
    Ok(path_value(&without_verbatim_prefix(&target)))
}

/// libuv's readlink reports ERROR_NOT_A_REPARSE_POINT (4390, Windows: not a link) as EINVAL, as
/// POSIX does. No POSIX errno is that large, so this is the same everywhere.
/// On Windows, listing a file fails with an error that translates to ENOENT (ERROR_DIRECTORY or
/// a missing path); libuv reports ENOTDIR, as POSIX does.
fn scandir_error(err: io::Error, dir: &Path) -> io::Error {
    if cfg!(windows) && dir.is_file() {
        return io::ErrorKind::NotADirectory.into();
    }
    err
}

fn readlink_error(err: io::Error) -> io::Error {
    if err.raw_os_error() == Some(4390) {
        return io::ErrorKind::InvalidInput.into();
    }
    err
}

fn unlink(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    let meta = fs::symlink_metadata(&path).map_err(|e| sys(e, "unlink", &path))?;
    if meta.is_dir() {
        return Err(sys(io::ErrorKind::IsADirectory.into(), "unlink", &path));
    }
    remove_entry(&path, &meta).map_err(|e| sys(e, "unlink", &path))?;
    Ok(OpValue::Undefined)
}

fn link(args: &mut Args) -> Result<OpValue, OpError> {
    let from = args.path()?;
    let to = args.path()?;
    fs::hard_link(&from, &to).map_err(|e| sys_dest(e, "link", &from, &to))?;
    Ok(OpValue::Undefined)
}

fn truncate(args: &mut Args) -> Result<OpValue, OpError> {
    let path = args.path()?;
    let len = args.int()?.max(0) as u64;
    let file = OpenOptions::new()
        .write(true)
        .open(&path)
        .map_err(|e| sys(e, "open", &path))?;
    file.set_len(len).map_err(|e| sys_fd(e, "ftruncate"))?;
    Ok(OpValue::Undefined)
}

// --- Constants ---------------------------------------------------------------------------------

/// `fs.constants`, in Node's order.
fn constants() -> OpValue {
    let mut out: Vec<(&str, i64)> = vec![
        ("UV_FS_SYMLINK_DIR", 1),
        ("UV_FS_SYMLINK_JUNCTION", 2),
        ("O_RDONLY", 0),
        ("O_WRONLY", 1),
        ("O_RDWR", 2),
        ("UV_DIRENT_UNKNOWN", 0),
        ("UV_DIRENT_FILE", 1),
        ("UV_DIRENT_DIR", 2),
        ("UV_DIRENT_LINK", 3),
        ("UV_DIRENT_FIFO", 4),
        ("UV_DIRENT_SOCKET", 5),
        ("UV_DIRENT_CHAR", 6),
        ("UV_DIRENT_BLOCK", 7),
        ("S_IFMT", 0o170000),
        ("S_IFREG", 0o100000),
        ("S_IFDIR", 0o040000),
        ("S_IFCHR", 0o020000),
    ];
    #[cfg(unix)]
    out.extend([
        ("S_IFBLK", 0o060000),
        ("S_IFIFO", 0o010000),
        ("S_IFLNK", 0o120000),
        ("S_IFSOCK", 0o140000),
        ("O_CREAT", libc::O_CREAT.into()),
        ("O_EXCL", libc::O_EXCL.into()),
        ("UV_FS_O_FILEMAP", 0),
        ("UV_FS_O_TEMPORARY", 0),
        ("UV_FS_O_SHORT_LIVED", 0),
        ("UV_FS_O_SEQUENTIAL", 0),
        ("UV_FS_O_RANDOM", 0),
        ("O_NOCTTY", libc::O_NOCTTY.into()),
        ("O_TRUNC", libc::O_TRUNC.into()),
        ("O_APPEND", libc::O_APPEND.into()),
        ("O_DIRECTORY", libc::O_DIRECTORY.into()),
    ]);
    #[cfg(any(target_os = "linux", target_os = "android"))]
    out.extend([("O_NOATIME", libc::O_NOATIME.into())]);
    #[cfg(unix)]
    out.extend([
        ("O_NOFOLLOW", libc::O_NOFOLLOW.into()),
        ("O_SYNC", libc::O_SYNC.into()),
        ("O_DSYNC", libc::O_DSYNC.into()),
    ]);
    #[cfg(any(target_os = "linux", target_os = "android"))]
    out.push(("O_DIRECT", libc::O_DIRECT.into()));
    #[cfg(unix)]
    out.extend([
        ("O_NONBLOCK", libc::O_NONBLOCK.into()),
        ("S_IRWXU", 0o700),
        ("S_IRUSR", 0o400),
        ("S_IWUSR", 0o200),
        ("S_IXUSR", 0o100),
        ("S_IRWXG", 0o070),
        ("S_IRGRP", 0o040),
        ("S_IWGRP", 0o020),
        ("S_IXGRP", 0o010),
        ("S_IRWXO", 0o007),
        ("S_IROTH", 0o004),
        ("S_IWOTH", 0o002),
        ("S_IXOTH", 0o001),
    ]);
    #[cfg(windows)]
    out.extend([
        ("S_IFLNK", 0o120000),
        ("O_CREAT", 0x100),
        ("O_EXCL", 0x400),
        ("UV_FS_O_FILEMAP", 0x2000_0000),
        ("UV_FS_O_TEMPORARY", 0x40),
        ("UV_FS_O_SHORT_LIVED", 0x1000),
        ("UV_FS_O_SEQUENTIAL", 0x20),
        ("UV_FS_O_RANDOM", 0x10),
        ("O_TRUNC", 0x200),
        ("O_APPEND", 8),
        ("S_IRUSR", 0o400),
        ("S_IWUSR", 0o200),
    ]);
    out.extend([
        ("F_OK", 0),
        ("R_OK", 4),
        ("W_OK", 2),
        ("X_OK", 1),
        ("UV_FS_COPYFILE_EXCL", 1),
        ("COPYFILE_EXCL", 1),
        ("UV_FS_COPYFILE_FICLONE", 2),
        ("COPYFILE_FICLONE", 2),
        ("UV_FS_COPYFILE_FICLONE_FORCE", 4),
        ("COPYFILE_FICLONE_FORCE", 4),
    ]);
    OpValue::Object(
        out.into_iter()
            .map(|(k, v)| (k.to_owned(), OpValue::Number(v as f64)))
            .collect(),
    )
}

// --- Windows -----------------------------------------------------------------------------------

#[cfg(windows)]
mod win {
    //! Windows stat (as libuv's `fs__stat_handle`) and junctions (as `fs__create_junction`).

    use std::ffi::c_void;
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    use windows_sys::Win32::Storage::FileSystem::{
        FileAttributeTagInfo, FileBasicInfo, FileStandardInfo, GetDiskFreeSpaceW,
        GetFileInformationByHandle, GetFileInformationByHandleEx, GetVolumePathNameW, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_TAG_INFO,
        FILE_BASIC_INFO, FILE_STANDARD_INFO,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    use super::{ms, stats_value, OpValue};

    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const NAME_SURROGATE_BIT: u32 = 0x2000_0000;
    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;

    pub(super) fn stat_path(path: &Path, follow: bool) -> io::Result<OpValue> {
        let mut flags = FILE_FLAG_BACKUP_SEMANTICS;
        if !follow {
            flags |= FILE_FLAG_OPEN_REPARSE_POINT;
        }
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(7)
            .custom_flags(flags)
            .open(path)?;
        stats_of(&file, !follow)
    }

    /// As in Node, Windows has no type and no numbers of files.
    pub(super) fn statfs_path(path: &Path) -> io::Result<[f64; 8]> {
        // The volume of a missing path is that of its drive.
        let path = path.metadata().and_then(|_| std::path::absolute(path))?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // A volume's path is no longer than the path, but for a last separator.
        let mut volume = vec![0u16; wide.len() + 1];
        // SAFETY: `wide` ends with a NUL, and the length is that of `volume`.
        if unsafe { GetVolumePathNameW(wide.as_ptr(), volume.as_mut_ptr(), volume.len() as u32) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let (mut sectors, mut bytes, mut free, mut total) = (0, 0, 0, 0);
        // SAFETY: `volume` was filled in and ends with a NUL; the four pointers are valid.
        if unsafe { GetDiskFreeSpaceW(volume.as_ptr(), &mut sectors, &mut bytes, &mut free, &mut total) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let cluster = f64::from(sectors) * f64::from(bytes);
        Ok([0.0, cluster, cluster, total.into(), free.into(), free.into(), 0.0, 0.0])
    }

    fn info<T: Default>(file: &File, class: i32) -> io::Result<T> {
        let mut out = T::default();
        // SAFETY: `out` is the struct `class` fills, with its size.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle() as _,
                class,
                &mut out as *mut T as *mut c_void,
                std::mem::size_of::<T>() as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(out)
    }

    /// FILETIME (100 ns since 1601) -> ms since 1970.
    fn filetime_ms(t: i64) -> f64 {
        let since_1970 = t - 116_444_736_000_000_000;
        ms(
            since_1970.div_euclid(10_000_000),
            since_1970.rem_euclid(10_000_000) * 100,
        )
    }

    /// libuv's stat of an open handle: uid, gid and rdev are 0, blksize 4096, and the mode is
    /// made from the attributes (0o666, or 0o444 when read-only).
    pub(super) fn stats_of(file: &File, lstat: bool) -> io::Result<OpValue> {
        let mut by_handle: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid handle and an out struct.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut by_handle) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let basic: FILE_BASIC_INFO = info(file, FileBasicInfo)?;
        let standard: FILE_STANDARD_INFO = info(file, FileStandardInfo)?;
        let attrs = basic.FileAttributes;
        let is_link = lstat
            && attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0
            && info::<FILE_ATTRIBUTE_TAG_INFO>(file, FileAttributeTagInfo)
                .is_ok_and(|tag| tag.ReparseTag & NAME_SURROGATE_BIT != 0);
        let (kind, size) = if is_link {
            (0o120000, standard.EndOfFile)
        } else if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
            (0o040000, 0)
        } else {
            (0o100000, standard.EndOfFile)
        };
        let permissions = if attrs & FILE_ATTRIBUTE_READONLY != 0 {
            0o444
        } else {
            0o666
        };
        let ino = (u64::from(by_handle.nFileIndexHigh) << 32) | u64::from(by_handle.nFileIndexLow);
        Ok(stats_value([
            by_handle.dwVolumeSerialNumber as f64,
            (kind | permissions) as f64,
            by_handle.nNumberOfLinks as f64,
            0.0,
            0.0,
            0.0,
            4096.0,
            ino as f64,
            size as f64,
            (standard.AllocationSize >> 9) as f64,
            filetime_ms(basic.LastAccessTime),
            filetime_ms(basic.LastWriteTime),
            filetime_ms(basic.ChangeTime),
            filetime_ms(basic.CreationTime),
        ]))
    }

    /// Makes `path` a junction (mount point) to the absolute directory `target`.
    pub(super) fn junction(target: &Path, path: &Path) -> io::Result<()> {
        let wide = |p: &Path| p.as_os_str().encode_wide().collect::<Vec<u16>>();
        let print = wide(&super::without_verbatim_prefix(target));
        let mut substitute: Vec<u16> = r"\??\".encode_utf16().collect();
        substitute.extend(&print);
        let bytes = |v: &[u16]| (v.len() * 2) as u16;
        // Header (8 bytes), the mount point fields (8), then both names, each NUL-terminated.
        let path_buffer_len = bytes(&substitute) + 2 + bytes(&print) + 2;
        let data_len = 8 + path_buffer_len;
        let mut buffer: Vec<u8> = Vec::with_capacity(8 + usize::from(data_len));
        buffer.extend(IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
        buffer.extend(data_len.to_le_bytes());
        buffer.extend(0u16.to_le_bytes());
        buffer.extend(0u16.to_le_bytes()); // SubstituteNameOffset
        buffer.extend(bytes(&substitute).to_le_bytes());
        buffer.extend((bytes(&substitute) + 2).to_le_bytes()); // PrintNameOffset
        buffer.extend(bytes(&print).to_le_bytes());
        for unit in substitute.iter().chain([&0]).chain(&print).chain([&0]) {
            buffer.extend(unit.to_le_bytes());
        }

        std::fs::create_dir(path)?;
        let result = (|| {
            let dir = OpenOptions::new()
                .access_mode(GENERIC_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)?;
            let mut returned = 0u32;
            // SAFETY: a valid handle and the reparse buffer with its length.
            let ok = unsafe {
                DeviceIoControl(
                    dir.as_raw_handle() as _,
                    FSCTL_SET_REPARSE_POINT,
                    buffer.as_ptr() as *const c_void,
                    buffer.len() as u32,
                    std::ptr::null_mut(),
                    0,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir(path);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(f: FsOp, args: Vec<OpValue>) -> Result<OpValue, OpError> {
        f(&mut Args::new(args))
    }

    #[test]
    fn only_an_integer_is_an_offset() {
        let opt_int = |value| Args::new(vec![value]).opt_int().map_err(|_| ());
        assert_eq!(opt_int(OpValue::Number(7.0)), Ok(Some(7)));
        assert_eq!(opt_int(OpValue::Null), Ok(None));
        for n in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1.5, 1e300] {
            assert_eq!(opt_int(OpValue::Number(n)), Err(()), "{n}");
        }
    }

    fn s(v: &str) -> OpValue {
        OpValue::String(v.into())
    }

    #[test]
    fn verbatim_prefixes_are_dropped() {
        assert_eq!(
            without_verbatim_prefix(Path::new(r"\\?\C:\x\y.js")),
            Path::new(r"C:\x\y.js")
        );
        assert_eq!(
            without_verbatim_prefix(Path::new(r"\\?\UNC\server\share\x.js")),
            Path::new(r"\\server\share\x.js")
        );
        assert_eq!(
            without_verbatim_prefix(Path::new("/a/b.js")),
            Path::new("/a/b.js")
        );
    }

    #[test]
    fn readlink_of_a_non_link_is_einval_on_windows_too() {
        let err = readlink_error(io::Error::from_raw_os_error(4390));
        let op = OpError::from_io(&err, "readlink", None);
        assert_eq!(op.code.as_deref(), Some("EINVAL"));
        let other = readlink_error(io::Error::from_raw_os_error(2));
        assert_eq!(other.raw_os_error(), Some(2));
    }

    #[test]
    fn times_before_1970() {
        assert_eq!(
            system_time_ms(UNIX_EPOCH - Duration::from_millis(1500)),
            -1500.0
        );
        assert_eq!(
            system_time_ms(UNIX_EPOCH + Duration::from_nanos(1_500_000)),
            1.5
        );
    }

    #[test]
    fn mkdir_recursive_reports_the_first_dir_made() {
        let root = std::env::temp_dir().join(format!("karui-fs-unit-{}", std::process::id()));
        let deep = root.join("a").join("b");
        let first = call(
            mkdir,
            vec![
                s(deep.to_str().unwrap()),
                OpValue::Bool(true),
                OpValue::Number(0o777 as f64),
            ],
        );
        assert_eq!(first, Ok(s(root.to_str().unwrap())));
        let again = call(
            mkdir,
            vec![
                s(deep.to_str().unwrap()),
                OpValue::Bool(true),
                OpValue::Number(0o777 as f64),
            ],
        );
        assert_eq!(again, Ok(OpValue::Undefined));
        let err = call(
            mkdir,
            vec![
                s(deep.to_str().unwrap()),
                OpValue::Bool(false),
                OpValue::Number(0o777 as f64),
            ],
        )
        .unwrap_err();
        assert_eq!(
            (err.code.as_deref(), err.syscall.as_deref()),
            (Some("EEXIST"), Some("mkdir"))
        );
        let err = call(
            mkdir,
            vec![
                s(deep.to_str().unwrap()),
                OpValue::Bool(true),
                OpValue::Number(0o777 as f64),
                s("shown"),
            ],
        );
        assert_eq!(err, Ok(OpValue::Undefined), "an existing dir is fine");
        let file = root.join("file");
        fs::write(&file, "").unwrap();
        let err = call(
            mkdir,
            vec![
                s(file.to_str().unwrap()),
                OpValue::Bool(true),
                OpValue::Number(0o777 as f64),
                s("shown"),
            ],
        )
        .unwrap_err();
        assert_eq!(
            (err.code.as_deref(), err.path.as_deref()),
            (Some("EEXIST"), Some("shown")),
            "errors name errorPath"
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn closing_twice_is_ebadf() {
        let path = std::env::temp_dir().join(format!("karui-fs-fd-{}", std::process::id()));
        let flags = constants_value("O_CREAT") | constants_value("O_WRONLY");
        let fd = call(
            open,
            vec![
                s(path.to_str().unwrap()),
                OpValue::Number(flags as f64),
                OpValue::Number(438.0),
            ],
        )
        .unwrap();
        let written = call(write, vec![fd.clone(), s("hi"), OpValue::Null]).unwrap();
        assert_eq!(written, OpValue::Number(2.0));
        assert_eq!(call(close, vec![fd.clone()]), Ok(OpValue::Undefined));
        let err = call(close, vec![fd]).unwrap_err();
        assert_eq!(
            (err.code.as_deref(), err.syscall.as_deref()),
            (Some("EBADF"), Some("close"))
        );
        fs::remove_file(&path).unwrap();
    }

    fn constants_value(name: &str) -> i64 {
        let OpValue::Object(fields) = constants() else {
            unreachable!()
        };
        match fields.into_iter().find(|(k, _)| k == name) {
            Some((_, OpValue::Number(n))) => n as i64,
            _ => panic!("no constant {name}"),
        }
    }
}
