//! Puts a downloaded build in the installed app's place. Until its checksum has been found right
//! the installed app isn't touched, and whatever fails leaves no file behind.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::SeqCst};

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha512};
use url::Url;

use crate::feed::{self, Release};

/// Many times the size of any build.
const MAX_DOWNLOAD: u64 = 1024 * 1024 * 1024;

/// What an installed app is replaced as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The file is replaced and keeps its name.
    AppImage(PathBuf),
    /// Windows: the downloaded installer replaces the app, and starts it.
    Nsis,
}

impl Target {
    /// How the app this process belongs to can be replaced. `None` when it can't be.
    pub fn current() -> Option<Target> {
        if cfg!(windows) {
            return Some(Target::Nsis);
        }
        // Whatever an AppImage starts inherits its `APPIMAGE` and `APPDIR`, which then name another
        // app: they are this one's only if it runs from that folder.
        let file = PathBuf::from(std::env::var_os("APPIMAGE")?);
        let folder = PathBuf::from(std::env::var_os("APPDIR")?).canonicalize().ok()?;
        let is_own = std::env::current_exe().ok()?.canonicalize().ok()?.starts_with(folder);
        (is_own && file.is_absolute() && file.is_file()).then_some(Target::AppImage(file))
    }
}

const RUNNING: u8 = 0;
const CANCELLED: u8 = 1;
const PLACING: u8 = 2;

/// How far an installation is, for the thread that shows it.
#[derive(Default)]
pub struct Progress {
    state: AtomicU8,
    done: AtomicU64,
    /// 0 while it is not known.
    total: AtomicU64,
    /// The unfinished download.
    part: Mutex<Option<PathBuf>>,
}

impl Progress {
    /// From 0 to 100, once the size is known.
    pub fn percent(&self) -> Option<u8> {
        let total = self.total.load(SeqCst);
        (total > 0).then(|| (self.done.load(SeqCst).min(total) * 100 / total) as u8)
    }

    /// Stops the installation and removes the download. `false` when it is too late: the app is
    /// being replaced.
    pub fn cancel(&self) -> bool {
        // Held, so that no download is made after this.
        let mut part = self.part();
        if self.state.compare_exchange(RUNNING, CANCELLED, SeqCst, SeqCst).is_err() {
            return false;
        }
        if let Some(part) = part.take() {
            let _ = std::fs::remove_file(part);
        }
        true
    }

    fn part(&self) -> std::sync::MutexGuard<'_, Option<PathBuf>> {
        self.part.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn check(&self) -> Result<()> {
        ensure!(self.state.load(SeqCst) != CANCELLED, "it was cancelled");
        Ok(())
    }

    /// From here on it can't be cancelled.
    fn start_placing(&self) -> Result<()> {
        let _part = self.part();
        let started = self.state.compare_exchange(RUNNING, PLACING, SeqCst, SeqCst);
        ensure!(started.is_ok(), "it was cancelled");
        Ok(())
    }
}

/// Downloads `release` and puts it in the place of the app at `target`.
pub fn install(release: &Release, target: &Target) -> Result<()> {
    install_with(release, target, &Progress::default(), || Ok(()))
}

/// The same, telling `progress`. `may_replace` is asked, and may wait, once the download is complete
/// and right.
pub fn install_with(
    release: &Release,
    target: &Target,
    progress: &Progress,
    may_replace: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let destination = match target {
        Target::AppImage(file) => file.clone(),
        Target::Nsis => installer_path().context("there is no folder for the download")?,
    };
    // Named after what is installed, never by the feed, and in its folder, so that it can be renamed
    // to it. This shows before the download whether the folder can be written to.
    let mut part = Part::create(&destination, progress)?;
    let sha512 = feed::decode_sha512(&release.sha512).context("the release has no proper checksum")?;
    download(release, &mut part.file, progress)?;
    part.file.sync_all().with_context(|| format!("writing {}", part.path.display()))?;
    ensure!(has_checksum(&mut part.file, &sha512, progress)?, "the download is damaged: its checksum is not the release's");
    may_replace()?;
    progress.start_placing()?;
    match target {
        Target::AppImage(_) => part.replace(&destination),
        Target::Nsis => run_installer(part, &destination, &sha512),
    }
}

/// The unfinished download, which is removed when dropped.
struct Part<'a> {
    path: PathBuf,
    file: File,
    progress: &'a Progress,
}

impl<'a> Part<'a> {
    fn create(destination: &Path, progress: &'a Progress) -> Result<Part<'a>> {
        let failure = || format!("{} can't be replaced", destination.display());
        let mut prefix = std::ffi::OsString::from(".");
        prefix.push(destination.file_name().with_context(failure)?);
        prefix.push(".karui-");
        remove_abandoned(destination, &prefix);
        prefix.push(std::process::id().to_string());
        let path = destination.with_file_name(prefix);
        let mut known = progress.part();
        progress.check()?;
        #[cfg(unix)]
        signals::remove_when_ended(Some(&path));
        // Never through a link, or into a file, that somebody else made.
        let file = File::options().read(true).write(true).create_new(true).open(&path).with_context(failure)?;
        *known = Some(path.clone());
        Ok(Part { path, file, progress })
    }

    fn replace(self, destination: &Path) -> Result<()> {
        let failure = || format!("{} can't be replaced", destination.display());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            self.file.set_permissions(std::fs::Permissions::from_mode(0o755)).with_context(failure)?;
            self.file.sync_all().with_context(failure)?;
        }
        std::fs::rename(&self.path, destination).with_context(failure)?;
        // So that it survives a power cut. It is in place either way.
        if let Some(folder) = destination.parent().and_then(|folder| File::open(folder).ok()) {
            let _ = folder.sync_all();
        }
        Ok(())
    }
}

impl Drop for Part<'_> {
    fn drop(&mut self) {
        // Gone already when it was renamed or cancelled.
        if self.progress.part().take().is_some() {
            let _ = std::fs::remove_file(&self.path);
        }
        #[cfg(unix)]
        signals::remove_when_ended(None);
    }
}

/// The end of the session, Ctrl+C or a closed terminal ends this process without dropping anything.
#[cfg(unix)]
mod signals {
    use std::ffi::{CString, c_char, c_int};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::Once;
    use std::sync::atomic::{AtomicPtr, Ordering::SeqCst};

    static FILE: AtomicPtr<c_char> = AtomicPtr::new(std::ptr::null_mut());

    /// Has these signals remove `file` before they end this process. Programs it starts, or
    /// becomes, get them as usual.
    pub fn remove_when_ended(file: Option<&Path>) {
        static HANDLED: Once = Once::new();
        HANDLED.call_once(|| {
            for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                // SAFETY: `end` only does what a signal handler may. One that is ignored stays so.
                unsafe {
                    let handler = end as extern "C" fn(c_int) as libc::sighandler_t;
                    if libc::signal(signal, handler) == libc::SIG_IGN {
                        libc::signal(signal, libc::SIG_IGN);
                    }
                }
            }
        });
        let file = file.and_then(|file| CString::new(file.as_os_str().as_bytes()).ok());
        // The old one is never freed: the handler may be reading it.
        FILE.store(file.map_or(std::ptr::null_mut(), CString::into_raw), SeqCst);
    }

    extern "C" fn end(signal: c_int) {
        let file = FILE.load(SeqCst);
        // SAFETY: these may be called in a signal handler, and `file` is a string that stays.
        unsafe {
            if !file.is_null() {
                libc::unlink(file);
            }
            // Takes effect when this returns: the process ends as it would have without this.
            libc::signal(signal, libc::SIG_DFL);
            libc::raise(signal);
        }
    }
}

/// Whether the file, as it is on disk now, has this checksum.
fn has_checksum(file: &mut File, sha512: &[u8; 64], progress: &Progress) -> Result<bool> {
    let reading = || "reading the download";
    std::io::Seek::rewind(file).with_context(reading)?;
    let mut hash = Sha512::new();
    let mut buffer = vec![0; 256 * 1024];
    loop {
        progress.check()?;
        match file.read(&mut buffer).with_context(reading)? {
            0 => return Ok(hash.finalize().as_slice() == sha512),
            n => hash.update(&buffer[..n]),
        }
    }
}

/// Removes the downloads of processes that were killed. Their names are `prefix` and a process id.
fn remove_abandoned(destination: &Path, prefix: &std::ffi::OsStr) {
    let Some(folder) = destination.parent().and_then(|folder| std::fs::read_dir(folder).ok()) else { return };
    for entry in folder.flatten() {
        let name = entry.file_name();
        let pid = name.as_encoded_bytes().strip_prefix(prefix.as_encoded_bytes());
        let pid = pid.and_then(|pid| std::str::from_utf8(pid).ok()?.parse().ok());
        if pid.is_some_and(|pid| crate::old_app::Process::running(pid).is_none()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn download(release: &Release, file: &mut File, progress: &Progress) -> Result<()> {
    let url = Url::parse(&release.url).context("the release has a wrong address")?;
    let limit = release.size.unwrap_or(MAX_DOWNLOAD);
    ensure!(limit <= MAX_DOWNLOAD, "the release is larger than any build should be");
    let response = feed::get(&url, None)?;
    let length = response.header("content-length").and_then(|length| length.parse::<u64>().ok());
    let too_large = "the download is larger than the release should be";
    ensure!(length.is_none_or(|length| length <= limit), too_large);
    progress.total.store(release.size.or(length).unwrap_or(0), SeqCst);
    let mut reader = response.into_reader();
    let mut buffer = vec![0; 64 * 1024];
    let mut done = 0;
    loop {
        progress.check()?;
        let n = match reader.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(err) => bail!("the download stopped: {err}"),
        };
        done += n as u64;
        ensure!(done <= limit, too_large);
        file.write_all(&buffer[..n]).context("writing the download")?;
        progress.done.store(done, SeqCst);
    }
}

/// Where the Windows installer is kept while it runs. The next one replaces it.
fn installer_path() -> Option<PathBuf> {
    let app = crate::App::current().map_or_else(|| "app".to_owned(), |app| app.name());
    let name: String = app.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let folder = crate::cache_root()?.join("karui");
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder.join(format!("{name}-electron-setup.exe")))
}

#[cfg(not(windows))]
fn run_installer(_part: Part, _path: &Path, _sha512: &[u8; 64]) -> Result<()> {
    bail!("an installer needs Windows")
}

/// Starts the downloaded installer as electron-updater does. It waits for the app to be closed and
/// starts the new one.
#[cfg(windows)]
fn run_installer(part: Part, path: &Path, sha512: &[u8; 64]) -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

    let progress = part.progress;
    let failure = "the installer can't be started";
    let app = crate::App::current().context("this program belongs to no app")?;
    let publishers = feed::publisher_names(&app.update_config().context("reading app-update.yml")?)?;
    std::fs::rename(&part.path, path).context(failure)?;
    drop(part);
    let start = || {
        // From here to the start nobody can write to it, and this is what is checked.
        let mut file = File::options().read(true).share_mode(FILE_SHARE_READ).open(path).context(failure)?;
        ensure!(has_checksum(&mut file, sha512, progress)?, "the download was changed");
        signature::check(path, &file, publishers.as_deref())?;
        std::process::Command::new(path).args(["--updated", "--force-run"]).spawn().context(failure)?;
        Ok(())
    };
    let started = start();
    // Its file is closed again, or this would fail.
    if started.is_err() {
        let _ = std::fs::remove_file(path);
    }
    started
}

#[cfg(windows)]
mod signature {
    use std::fs::File;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    use anyhow::{Result, bail, ensure};
    use windows_sys::Win32::Foundation::{FALSE, HANDLE};
    use windows_sys::Win32::Security::Cryptography::{CERT_NAME_STR_REVERSE_FLAG, CERT_X500_NAME_STR, CertNameToStrW};
    use windows_sys::Win32::Security::WinTrust::{
        WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_FILE,
        WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain,
        WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
    };

    use crate::signer;

    /// Fails unless Windows finds the signature of the program at `path`, open as `file`, valid, and
    /// it is by one of `expected`, if given. No error says who signed it or who should have.
    pub fn check(path: &Path, file: &File, expected: Option<&[String]>) -> Result<()> {
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut info = WINTRUST_FILE_INFO {
            cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: path.as_ptr(),
            hFile: file.as_raw_handle(),
            pgKnownSubject: std::ptr::null_mut(),
        };
        let mut data = WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            // As `Get-AuthenticodeSignature` and electron-updater do: no server is asked.
            fdwRevocationChecks: WTD_REVOKE_NONE,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
            dwStateAction: WTD_STATEACTION_VERIFY,
            ..Default::default()
        };
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        // SAFETY: every pointer is to a local that outlives both calls, and the second one frees what
        // the first one kept, which only `subject` reads before.
        let (status, subject) = unsafe {
            let status = WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast());
            let subject = if status == 0 && expected.is_some() { subject(data.hWVTStateData) } else { None };
            data.dwStateAction = WTD_STATEACTION_CLOSE;
            WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast());
            (status, subject)
        };
        if status != 0 {
            bail!("the installer has no valid signature ({:#010x})", status as u32);
        }
        if let Some(expected) = expected {
            // One that can't be read is somebody else's.
            let is_expected = subject.is_some_and(|subject| signer::is_expected(&subject, expected));
            ensure!(is_expected, "the installer is signed by somebody else");
        }
        Ok(())
    }

    /// The subject of the certificate that the program was signed with, written as .NET does, and so
    /// `Get-AuthenticodeSignature`, which electron-updater asks.
    ///
    /// # Safety
    /// `state` is what `WinVerifyTrust` left in `hWVTStateData`, and isn't closed yet.
    unsafe fn subject(state: HANDLE) -> Option<String> {
        // SAFETY: each pointer is into what `state` keeps, and is only followed if it isn't null. The
        // buffer has the size that is given for it.
        unsafe {
            let provider = WTHelperProvDataFromStateData(state);
            if provider.is_null() {
                return None;
            }
            let signer = WTHelperGetProvSignerFromChain(provider, 0, FALSE, 0);
            if signer.is_null() {
                return None;
            }
            // The first of the chain is the signer's own.
            let certificate = WTHelperGetProvCertFromChain(signer, 0).as_ref()?.pCert.as_ref()?;
            let name = &raw const certificate.pCertInfo.as_ref()?.Subject;
            let write = |buffer: *mut u16, size| {
                CertNameToStrW(certificate.dwCertEncodingType, name, CERT_X500_NAME_STR | CERT_NAME_STR_REVERSE_FLAG, buffer, size)
            };
            let size = write(std::ptr::null_mut(), 0);
            let mut text = vec![0; size as usize];
            let written = write(text.as_mut_ptr(), size) as usize;
            // Both count the NUL at the end.
            String::from_utf16(text.get(..written.checked_sub(1)?)?).ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_and_replacing_exclude_each_other() {
        let dir = std::env::temp_dir().join(format!("karui-progress-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cancelled = Progress::default();
        let part = Part::create(&dir.join("app"), &cancelled).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert!(cancelled.cancel());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "gone, though the download has it open");
        drop(part);
        assert!(cancelled.start_placing().is_err() && cancelled.check().is_err());
        assert!(Part::create(&dir.join("app"), &cancelled).is_err());

        let placing = Progress::default();
        placing.start_placing().unwrap();
        assert!(!placing.cancel());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn percent_is_known_with_the_size() {
        let progress = Progress::default();
        assert_eq!(progress.percent(), None);
        progress.total.store(200, SeqCst);
        progress.done.store(50, SeqCst);
        assert_eq!(progress.percent(), Some(25));
        progress.done.store(500, SeqCst);
        assert_eq!(progress.percent(), Some(100));
    }

    /// Windows' own programs have no signature inside; Node's has one.
    #[cfg(windows)]
    #[test]
    fn only_a_valid_signature_is_accepted() {
        let check_for = |path: &Path, expected: Option<&[String]>| signature::check(path, &File::open(path).unwrap(), expected);
        let check = |path: &Path| check_for(path, None);
        let unsigned = std::env::current_exe().unwrap();
        for expected in [None, Some(["Somebody else".to_owned()].as_slice())] {
            let error = check_for(&unsigned, expected).unwrap_err().to_string();
            assert!(error.contains("no valid signature"), "{error}");
        }
        let path = std::env::var_os("PATH").unwrap();
        let Some(signed) = std::env::split_paths(&path).map(|dir| dir.join("node.exe")).find(|file| file.is_file()) else {
            println!("SKIPPED: Node is not on PATH");
            return;
        };
        check(&signed).unwrap();
        for expected in [["Somebody else".to_owned()].as_slice(), &["CN=Somebody else".to_owned()], &[]] {
            let error = check_for(&signed, Some(expected)).unwrap_err().to_string();
            assert_eq!(error, "the installer is signed by somebody else");
        }
        let mut bytes = std::fs::read(&signed).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        let changed = std::env::temp_dir().join(format!("karui-changed-{}.exe", std::process::id()));
        std::fs::write(&changed, bytes).unwrap();
        let error = check(&changed).unwrap_err().to_string();
        std::fs::remove_file(&changed).unwrap();
        assert!(error.contains("no valid signature"), "{error}");
    }
}
