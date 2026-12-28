//! What the user sees when KarUI can't start the app: the question, the download's window and the
//! messages. On Linux they are other programs' dialogs, as this one is linked to no toolkit.
//! Everything said is on stderr too.

use crate::{App, log};
use crate::install::Target;

#[cfg(target_os = "linux")]
pub use linux::{has_display, outside, tell};
#[cfg(target_os = "linux")]
use linux::{ask, open_page};
#[cfg(windows)]
pub use windows::tell;
#[cfg(windows)]
use windows::{ask, open_page};

/// Chooses an answer without a dialog, for tests: `install`, `try-again` or `quit`. It is the same
/// answer the user could give, so nothing is checked less.
pub const ANSWER_ENV: &str = "KARUI_RESCUE_ANSWER";

/// Why the app can't start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    NoGpu(String),
    /// The last launches never drew a frame.
    KeepsFailing,
    CannotLoad(String),
}

impl Reason {
    /// As one argument of `--rescue`.
    pub fn to_arg(&self) -> String {
        match self {
            Reason::NoGpu(detail) => format!("no-gpu:{detail}"),
            Reason::KeepsFailing => "keeps-failing".to_owned(),
            Reason::CannotLoad(detail) => format!("cannot-load:{detail}"),
        }
    }

    pub fn from_arg(arg: &str) -> Option<Reason> {
        let (reason, detail) = arg.split_once(':').unwrap_or((arg, ""));
        match reason {
            "no-gpu" => Some(Reason::NoGpu(detail.to_owned())),
            "keeps-failing" => Some(Reason::KeepsFailing),
            "cannot-load" => Some(Reason::CannotLoad(detail.to_owned())),
            _ => None,
        }
    }

    fn text(&self) -> String {
        let with = |reason: &str, detail: &str| match plain(detail) {
            detail if detail.is_empty() => reason.to_owned(),
            detail => format!("{reason} ({detail})"),
        };
        match self {
            Reason::NoGpu(detail) => with("no working graphics driver was found", detail),
            Reason::KeepsFailing => "it ended twice before its window opened".to_owned(),
            Reason::CannotLoad(detail) => with("it doesn't work with this system", detail),
        }
    }
}

/// An error message as part of a sentence: one line, not too long, and without the characters that
/// would make kdialog read it as HTML.
fn plain(detail: &str) -> String {
    let line = detail.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let line: String = line.chars().filter(|c| !c.is_control() && !"<>\\".contains(*c)).collect();
    let short: String = line.chars().take(200).collect();
    let end = if short.len() < line.len() { "…" } else { "" };
    format!("{}{end}", short.trim_end_matches('.'))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    InstallElectron,
    TryAgain,
    Quit,
    /// Nobody could be asked. The message is on stderr.
    NoDialog,
}

impl Choice {
    fn label(self) -> &'static str {
        match self {
            Choice::InstallElectron => "Install the Electron version",
            Choice::TryAgain => "Try again",
            Choice::Quit | Choice::NoDialog => "Quit",
        }
    }
}

/// The name of the app this process belongs to.
fn app_name() -> String {
    App::current().map_or_else(|| "KarUI".to_owned(), |app| app.display_name())
}

fn message(name: &str, reason: &Reason, then: &str) -> String {
    let reason = reason.text();
    format!("{name}'s new version couldn't start on this computer: {reason}. {then}Your mods and settings are kept.")
}

/// The message for a user who has to install the Electron version by hand.
fn message_with_address(name: &str, reason: &Reason, page: Option<&str>) -> String {
    let then = page.map(|page| format!("The Electron version is at {page} . ")).unwrap_or_default();
    message(name, reason, &then)
}

/// Says why the app can't start and where to get the Electron version, on stderr only.
pub fn report(reason: &Reason) {
    let page = App::current().and_then(|app| app.release_page());
    log(message_with_address(&app_name(), reason, page.as_deref()));
}

/// Tells the user why the app can't start, and asks what to do about it.
pub fn offer(reason: &Reason) -> Choice {
    let name = app_name();
    let page = App::current().and_then(|app| app.release_page());
    let by_hand = message_with_address(&name, reason, page.as_deref());
    let can_install = page.is_some() && Target::current().is_some();
    let mut choices = Vec::new();
    if can_install {
        choices.push(Choice::InstallElectron);
    }
    if *reason == Reason::KeepsFailing {
        choices.push(Choice::TryAgain);
    }
    // Last: it is also what closing the dialog means.
    choices.push(Choice::Quit);
    let text = match can_install {
        true => message(&name, reason, "You can install the Electron version instead. "),
        false => by_hand.clone(),
    };
    log(&text);

    let answer = match answer_for_tests() {
        Some(answer) => Some(answer).filter(|answer| choices.contains(answer)).or(Some(Choice::Quit)),
        None => ask(&format!("{name} can't start"), &text, &choices),
    };
    answer.unwrap_or_else(|| {
        if text != by_hand {
            log(&by_hand);
        }
        if let Some(page) = &page {
            open_page(page);
        }
        Choice::NoDialog
    })
}

fn answer_for_tests() -> Option<Choice> {
    match std::env::var(ANSWER_ENV).ok()?.as_str() {
        "install" => Some(Choice::InstallElectron),
        "try-again" => Some(Choice::TryAgain),
        _ => Some(Choice::Quit),
    }
}

/// Says that installing the Electron version failed, and where to get it.
pub fn report_failure(error: &anyhow::Error) {
    let name = app_name();
    let page = App::current().and_then(|app| app.release_page());
    let page = page.map(|page| format!(" You can download it from {page} .")).unwrap_or_default();
    let error = error.chain().map(|cause| plain(&cause.to_string())).collect::<Vec<_>>().join(": ");
    say(&name, &format!("The Electron version of {name} couldn't be installed: {error}. The installed version wasn't changed.{page}"));
}

/// Says that the app couldn't be started again, by this program. `installed`: it is the Electron
/// version now.
pub fn report_not_started(installed: bool, error: &std::io::Error) {
    let name = app_name();
    let error = plain(&error.to_string());
    say(&name, &match installed {
        true => format!("The Electron version of {name} is installed, but it couldn't be started: {error}. Start {name} again."),
        false => format!("{name} couldn't be started: {error}."),
    });
}

/// Says that the user is already being asked, or the Electron version installed.
pub fn report_busy(windowless: bool) {
    let name = app_name();
    let text = format!("{name} can't start now: another window is already offering or installing its Electron version.");
    if windowless { log(&text) } else { say(&name, &text) }
}

fn say(title: &str, text: &str) {
    log(text);
    if answer_for_tests().is_none() {
        tell(title, text);
    }
}

/// What the download's window has come to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Open,
    /// The user pressed Cancel or closed it.
    Cancelled,
    /// There is none. The download goes on.
    Gone,
}

/// The window that shows how far the download is. It closes when dropped.
pub struct Window(#[cfg(target_os = "linux")] linux::Window, #[cfg(windows)] windows::Window);

impl Window {
    pub fn open() -> Window {
        let name = app_name();
        let text = format!("Downloading the Electron version of {name}…");
        log(&text);
        #[cfg(target_os = "linux")]
        return Window(linux::Window::open(&name, &text, answer_for_tests().is_none()));
        #[cfg(windows)]
        return Window(windows::Window::open(&name, &text, answer_for_tests().is_none()));
    }

    pub fn show(&mut self, percent: Option<u8>) -> Shown {
        self.0.show(percent)
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs::File;
    use std::io::Write;
    use std::os::fd::FromRawFd;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::os::unix::fs::FileExt;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Child, Command, Output, Stdio};
    use std::time::{Duration, Instant};

    use super::{Choice, Shown};

    /// What an AppImage's runtime, `AppRun`, electron-updater and a test set for this app only.
    const OWN_VARIABLES: [&str; 8] = [
        "APPIMAGE",
        "APPDIR",
        "ARGV0",
        "OWD",
        "APPIMAGE_SILENT_INSTALL",
        "APPIMAGE_EXIT_AFTER_INSTALL",
        "KARUI_LAUNCHER",
        super::ANSWER_ENV,
    ];
    /// The lists `AppRun` puts the AppImage's folders in.
    const LISTS: [&str; 4] = ["PATH", "LD_LIBRARY_PATH", "XDG_DATA_DIRS", "GSETTINGS_SCHEMA_DIR"];

    /// A program that is not part of this app, in the environment this app was started in: the
    /// libraries in the AppImage are not meant for it, and its folder goes away with this app.
    pub fn outside(program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        for name in OWN_VARIABLES {
            command.env_remove(name);
        }
        let Some(appdir) = std::env::var_os("APPDIR").filter(|dir| !dir.is_empty()) else { return command };
        for name in LISTS {
            let Some(list) = std::env::var_os(name) else { continue };
            let is_kept = |entry: &&[u8]| !entry.is_empty() && !std::path::Path::new(std::ffi::OsStr::from_bytes(entry)).starts_with(&appdir);
            let kept: Vec<&[u8]> = list.as_bytes().split(|b| *b == b':').filter(is_kept).collect();
            if kept.is_empty() {
                command.env_remove(name);
            } else {
                command.env(name, std::ffi::OsString::from_vec(kept.join(&b':')));
            }
        }
        command
    }

    /// How long a dialog program that can't show anything may take to end.
    const FAILING: Duration = Duration::from_secs(3);

    /// Shows `message` with the first dialog program that can. It does not wait for the user: this
    /// app has nothing left to do.
    pub fn tell(title: &str, message: &str) {
        let programs: [(&str, &[&str]); 3] = [
            ("kdialog", &["--title", title, "--error", message]),
            ("zenity", &["--error", "--no-markup", "--title", title, "--text", message]),
            ("xmessage", &["-center", message]),
        ];
        for (program, args) in programs {
            // Not a pipe: writing to one whose reader is gone, as this process soon is, ends a program.
            let errors = memory_file();
            let to = errors.as_ref().and_then(|file| file.try_clone().ok()).map_or_else(Stdio::null, Stdio::from);
            let child = outside(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(to).spawn();
            let Ok(mut child) = child else { continue };
            let deadline = Instant::now() + FAILING;
            let status = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status,
                    Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
                    _ => return,
                }
            };
            let mut stderr = vec![0; 64 * 1024];
            // Its place in the file is shared with the program's.
            let length = errors.and_then(|file| file.read_at(&mut stderr, 0).ok()).unwrap_or(0);
            stderr.truncate(length);
            if answer(&Output { status, stdout: Vec::new(), stderr }).is_some() {
                return;
            }
        }
    }

    fn memory_file() -> Option<File> {
        // SAFETY: the name ends with a NUL, and the descriptor is checked and owned by nobody else.
        unsafe {
            let file = libc::memfd_create(c"dialog".as_ptr(), libc::MFD_CLOEXEC);
            (file >= 0).then(|| File::from_raw_fd(file))
        }
    }

    pub fn has_display() -> bool {
        ["WAYLAND_DISPLAY", "DISPLAY"].iter().any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
    }

    /// The program's exit code, if it showed its dialog. All three exit with 1 both for the user's
    /// "no" and when they can't open the display, which only their message tells apart; kdialog
    /// crashes then.
    fn answer(output: &Output) -> Option<i32> {
        let stderr = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
        let failed = output.status.signal().is_some() || stderr.contains("open display");
        output.status.code().filter(|code| !failed && !matches!(code, 126 | 127 | 255))
    }

    /// `None` if no dialog could be shown. The last of `choices` is what closing it means.
    pub fn ask(title: &str, text: &str, choices: &[Choice]) -> Option<Choice> {
        if !has_display() {
            return None;
        }
        let label = |i: usize| choices[i].label();
        let last = *choices.last()?;

        let mut kdialog = outside("kdialog");
        kdialog.args(["--title", title]);
        match choices.len() {
            1 => kdialog.args(["--ok-label", label(0), "--error", text]),
            2 => kdialog.args(["--yes-label", label(0), "--no-label", label(1), "--yesno", text]),
            _ => kdialog.args(["--yes-label", label(0), "--no-label", label(1), "--cancel-label", label(2)]).args(["--yesnocancel", text]),
        };
        if let Some(code) = kdialog.stdin(Stdio::null()).output().ok().as_ref().and_then(answer) {
            return Some(usize::try_from(code).ok().and_then(|i| choices.get(i)).copied().unwrap_or(last));
        }

        let mut zenity = outside("zenity");
        zenity.args(["--no-markup", "--title", title, "--text", text, "--ok-label", label(0)]);
        match choices.len() {
            1 => zenity.arg("--error"),
            n => zenity.args(["--question", "--cancel-label", label(n - 1)]),
        };
        if choices.len() > 2 {
            // It prints its label.
            zenity.args(["--extra-button", label(1)]);
        }
        if let Ok(output) = zenity.stdin(Stdio::null()).output()
            && let Some(code) = answer(&output)
        {
            let extra = String::from_utf8_lossy(&output.stdout).trim() == label(1.min(choices.len() - 1));
            return Some(if code == 0 { choices[0] } else if extra { choices[1] } else { last });
        }

        // Each button's exit code; 1 stays for a closed window.
        let buttons: Vec<String> = choices.iter().enumerate().map(|(i, choice)| format!("{}:{}", choice.label(), 10 + i)).collect();
        let mut xmessage = outside("xmessage");
        xmessage.args(["-center", "-title", title, "-buttons", &buttons.join(","), text]);
        let code = xmessage.stdin(Stdio::null()).output().ok().as_ref().and_then(answer)?;
        Some(usize::try_from(code - 10).ok().and_then(|i| choices.get(i)).copied().unwrap_or(last))
    }

    /// Opens the page in the browser, and does not wait for it.
    pub fn open_page(page: &str) {
        if has_display() {
            let mut open = outside("xdg-open");
            let _ = open.arg(page).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        }
    }

    /// zenity has a progress bar. kdialog's needs a D-Bus tool that not every KDE has, so there, and
    /// in xmessage, it is a message with a Cancel button.
    pub struct Window {
        /// The programs still to try, the next one last.
        programs: Vec<Command>,
        child: Option<Child>,
        shown: Option<u8>,
    }

    impl Window {
        pub fn open(title: &str, text: &str, is_wanted: bool) -> Window {
            let mut programs = Vec::new();
            if is_wanted && has_display() {
                let mut add = |program: &str, args: &[&str]| {
                    let mut command = outside(program);
                    command.args(args);
                    programs.push(command);
                };
                add("xmessage", &["-center", "-title", title, "-buttons", "Cancel:10", text]);
                add("kdialog", &["--title", title, "--ok-label", "Cancel", "--msgbox", text]);
                add("zenity", &["--progress", "--title", title, "--text", text]);
            }
            let mut window = Window { programs, child: None, shown: None };
            window.next();
            window
        }

        /// Starts the next program that is installed.
        fn next(&mut self) {
            self.child = None;
            self.shown = None;
            while let Some(mut command) = self.programs.pop() {
                command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
                if let Ok(child) = command.spawn() {
                    self.child = Some(child);
                    return;
                }
            }
        }

        pub fn show(&mut self, percent: Option<u8>) -> Shown {
            loop {
                let Some(child) = &mut self.child else { return Shown::Gone };
                if matches!(child.try_wait(), Ok(None)) {
                    // zenity reads a number on each line; the others don't read. It would end by
                    // itself, or enable its OK button, at 100.
                    if let Some(percent) = percent.map(|p| p.min(99)).filter(|p| self.shown != Some(*p)) {
                        self.shown = Some(percent);
                        if let Some(input) = &mut child.stdin {
                            let _ = writeln!(input, "{percent}");
                        }
                    }
                    return Shown::Open;
                }
                let output = self.child.take().and_then(|child| child.wait_with_output().ok());
                if output.as_ref().and_then(answer).is_some() {
                    self.programs.clear();
                    return Shown::Cancelled;
                }
                self.next();
            }
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            if let Some(mut child) = self.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
    use std::thread::JoinHandle;

    use windows_sys::Win32::Foundation::{E_NOTIMPL, HWND, LPARAM, S_OK, WPARAM};
    use windows_sys::Win32::UI::Controls::{
        PBST_NORMAL, TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TD_ERROR_ICON, TDCBF_CANCEL_BUTTON,
        TDF_ALLOW_DIALOG_CANCELLATION, TDF_CALLBACK_TIMER, TDF_SHOW_MARQUEE_PROGRESS_BAR, TDM_CLICK_BUTTON,
        TDM_SET_MARQUEE_PROGRESS_BAR, TDM_SET_PROGRESS_BAR_MARQUEE, TDM_SET_PROGRESS_BAR_POS,
        TDM_SET_PROGRESS_BAR_STATE, TDN_CREATED, TDN_TIMER,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDCANCEL, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW, SW_SHOWNORMAL, SendMessageW,
    };
    use windows_sys::core::HRESULT;

    use super::{Choice, Shown};

    /// Above the ids of Windows' own buttons.
    const FIRST_ID: i32 = 100;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    pub fn tell(title: &str, message: &str) {
        let (text, title) = (wide(message), wide(title));
        // SAFETY: both buffers end with a NUL and outlive the call.
        unsafe {
            MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
        }
    }

    pub fn open_page(page: &str) {
        let (open, page) = (wide("open"), wide(page));
        // SAFETY: as above.
        unsafe {
            ShellExecuteW(std::ptr::null_mut(), open.as_ptr(), page.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
        }
    }

    /// `TaskDialogIndirect`, which only Common Controls 6 has. A program whose manifest doesn't ask
    /// for that version wouldn't start if it were linked, so it is looked up here.
    ///
    /// # Safety
    /// What `config` points to must outlive the call.
    unsafe fn task_dialog(config: &TASKDIALOGCONFIG, pressed: &mut i32) -> HRESULT {
        type TaskDialogIndirect =
            unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut i32) -> HRESULT;
        let library = wide("comctl32.dll");
        // SAFETY: the names end with a NUL, a missing library or function is checked, and the
        // function found under this name has this type. The library stays loaded.
        unsafe {
            let library = LoadLibraryExW(library.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if library.is_null() {
                return E_NOTIMPL;
            }
            let Some(found) = GetProcAddress(library, c"TaskDialogIndirect".as_ptr().cast()) else { return E_NOTIMPL };
            let call = std::mem::transmute::<unsafe extern "system" fn() -> isize, TaskDialogIndirect>(found);
            call(config, pressed, std::ptr::null_mut(), std::ptr::null_mut())
        }
    }

    /// `None` if no dialog could be shown. The last of `choices` is what closing it means.
    pub fn ask(title: &str, text: &str, choices: &[Choice]) -> Option<Choice> {
        let (title, text) = (wide(title), wide(text));
        let labels: Vec<Vec<u16>> = choices.iter().map(|choice| wide(choice.label())).collect();
        let button = |(i, label): (usize, &Vec<u16>)| TASKDIALOG_BUTTON { nButtonID: FIRST_ID + i as i32, pszButtonText: label.as_ptr() };
        let buttons: Vec<TASKDIALOG_BUTTON> = labels.iter().enumerate().map(button).collect();
        let config = TASKDIALOGCONFIG {
            cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
            dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
            pszWindowTitle: title.as_ptr(),
            Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: TD_ERROR_ICON },
            pszContent: text.as_ptr(),
            cButtons: buttons.len() as u32,
            pButtons: buttons.as_ptr(),
            nDefaultButton: FIRST_ID,
            ..Default::default()
        };
        let mut pressed = 0;
        // SAFETY: the config points to locals that outlive the call.
        let result = unsafe { task_dialog(&config, &mut pressed) };
        let chosen = usize::try_from(pressed - FIRST_ID).ok().and_then(|i| choices.get(i));
        (result == S_OK).then(|| chosen.or(choices.last()).copied()).flatten()
    }

    const UNKNOWN: u8 = u8::MAX;

    /// What the dialog's thread and its owner tell each other.
    struct State {
        percent: AtomicU8,
        /// What the bar shows; only the dialog's thread uses it.
        shown: AtomicU8,
        is_over: AtomicBool,
        is_cancelled: AtomicBool,
    }

    pub struct Window {
        state: Arc<State>,
        thread: Option<JoinHandle<()>>,
    }

    impl Window {
        pub fn open(title: &str, text: &str, is_wanted: bool) -> Window {
            let state = Arc::new(State {
                percent: AtomicU8::new(UNKNOWN),
                shown: AtomicU8::new(UNKNOWN),
                is_over: AtomicBool::new(false),
                is_cancelled: AtomicBool::new(false),
            });
            let (title, text, shared) = (wide(title), wide(text), state.clone());
            let thread = is_wanted.then(|| std::thread::spawn(move || show(&title, &text, &shared)));
            Window { state, thread }
        }

        pub fn show(&mut self, percent: Option<u8>) -> Shown {
            self.state.percent.store(percent.unwrap_or(UNKNOWN), SeqCst);
            match &self.thread {
                Some(_) if self.state.is_cancelled.load(SeqCst) => Shown::Cancelled,
                Some(thread) if !thread.is_finished() => Shown::Open,
                _ => Shown::Gone,
            }
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            self.state.is_over.store(true, SeqCst);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn show(title: &[u16], text: &[u16], state: &State) {
        let config = TASKDIALOGCONFIG {
            cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
            dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_SHOW_MARQUEE_PROGRESS_BAR | TDF_CALLBACK_TIMER,
            dwCommonButtons: TDCBF_CANCEL_BUTTON,
            pszWindowTitle: title.as_ptr(),
            pszContent: text.as_ptr(),
            pfCallback: Some(on_event),
            lpCallbackData: (&raw const *state) as isize,
            ..Default::default()
        };
        let mut pressed = 0;
        // SAFETY: the config points to what outlives the call, and only the callback, called during
        // it, uses the state behind the pointer.
        let result = unsafe { task_dialog(&config, &mut pressed) };
        // The callback closes it with the same button once the download is over.
        if result == S_OK && !state.is_over.load(SeqCst) {
            state.is_cancelled.store(true, SeqCst);
        }
    }

    /// Called about five times a second.
    unsafe extern "system" fn on_event(window: HWND, event: u32, _: WPARAM, _: LPARAM, data: isize) -> HRESULT {
        // SAFETY: `show` passed a `State` that outlives the dialog.
        let state = unsafe { &*(data as *const State) };
        // SAFETY: messages to the dialog that is calling, with plain numbers.
        let send = |message: i32, w: usize, l: isize| unsafe { SendMessageW(window, message as u32, w, l) };
        if event == TDN_CREATED as u32 {
            send(TDM_SET_PROGRESS_BAR_MARQUEE, 1, 0);
        } else if event == TDN_TIMER as u32 {
            let percent = state.percent.load(SeqCst);
            if state.is_over.load(SeqCst) {
                send(TDM_CLICK_BUTTON, IDCANCEL as usize, 0);
            } else if percent != UNKNOWN && percent != state.shown.swap(percent, SeqCst) {
                send(TDM_SET_MARQUEE_PROGRESS_BAR, 0, 0);
                send(TDM_SET_PROGRESS_BAR_STATE, PBST_NORMAL as usize, 0);
                send(TDM_SET_PROGRESS_BAR_POS, usize::from(percent), 0);
            }
        }
        S_OK
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_survives_being_an_argument() {
        for reason in [Reason::NoGpu("a: b".into()), Reason::KeepsFailing, Reason::CannotLoad(String::new())] {
            assert_eq!(Reason::from_arg(&reason.to_arg()), Some(reason));
        }
        assert_eq!(Reason::from_arg("nonsense"), None);
    }

    #[test]
    fn a_reason_is_one_short_plain_line() {
        let text = Reason::CannotLoad("\n  <b>a</b>\u{1b}[1m \\n b.\nsecond\n".into()).text();
        assert_eq!(text, "it doesn't work with this system (ba/b[1m n b)");
        assert_eq!(Reason::NoGpu(" \n".into()).text(), "no working graphics driver was found");
        assert!(Reason::NoGpu("é".repeat(5000)).text().chars().count() < 300);
    }

    #[test]
    fn a_message_promises_an_installation_only_when_there_is_one() {
        let by_hand = message_with_address("HML", &Reason::KeepsFailing, Some("https://example.com/x"));
        let expected = "HML's new version couldn't start on this computer: it ended twice before its window opened. \
                        The Electron version is at https://example.com/x . Your mods and settings are kept.";
        assert_eq!(by_hand, expected);
        assert!(message_with_address("HML", &Reason::KeepsFailing, None).ends_with("opened. Your mods and settings are kept."));
    }

    /// These open real dialogs, for a computer whose desktop nobody uses, or a session without one:
    /// `cargo test -p karui-rescue --lib -- --ignored`.
    #[cfg(windows)]
    mod shown {
        use std::time::{Duration, Instant};

        use windows_sys::Win32::UI::Controls::TDM_CLICK_BUTTON;
        use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IDCANCEL, PostMessageW};

        use super::*;

        /// Windows fails with 0x800403E9 when two task dialogs open at the same moment, which the
        /// rescue never does.
        static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

        /// Presses the button `id` of the dialog with this title once it is there.
        fn press(title: &str, id: i32) {
            let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                // SAFETY: the title ends with a NUL, and the message carries plain numbers.
                unsafe {
                    let window = FindWindowW(std::ptr::null(), title.as_ptr());
                    if !window.is_null() {
                        PostMessageW(window, TDM_CLICK_BUTTON as u32, id as usize, 0);
                        return;
                    }
                }
                assert!(Instant::now() < deadline, "no dialog");
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        #[test]
        #[ignore = "opens dialogs"]
        fn each_button_is_its_choice_and_closing_is_the_last() {
            let _turn = ONE_AT_A_TIME.lock();
            let choices = [Choice::InstallElectron, Choice::TryAgain, Choice::Quit];
            for (id, expected) in [(100, choices[0]), (101, choices[1]), (102, choices[2]), (IDCANCEL, choices[2])] {
                let title = format!("KarUI test {id}");
                let asked = title.clone();
                let answer = std::thread::spawn(move || windows::ask(&asked, "A question", &choices));
                press(&title, id);
                assert_eq!(answer.join().unwrap(), Some(expected));
            }
        }

        #[test]
        #[ignore = "opens dialogs"]
        fn the_download_window_can_be_cancelled_and_closes_when_dropped() {
            let _turn = ONE_AT_A_TIME.lock();
            for is_pressed in [true, false] {
                let title = format!("KarUI test download {is_pressed}");
                let mut window = windows::Window::open(&title, "Downloading…", true);
                let deadline = Instant::now() + Duration::from_secs(30);
                for percent in [None, Some(10), Some(60)] {
                    assert_eq!(window.show(percent), Shown::Open);
                    std::thread::sleep(Duration::from_millis(400));
                }
                if is_pressed {
                    press(&title, IDCANCEL);
                    while window.show(None) == Shown::Open {
                        assert!(Instant::now() < deadline, "still open");
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    assert_eq!(window.show(None), Shown::Cancelled);
                }
                // Would not return if the dialog stayed.
                drop(window);
            }
        }
    }
}
