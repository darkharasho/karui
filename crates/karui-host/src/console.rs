//! A Windows program with windows has no console, so what it prints is lost. Started from a console,
//! it uses that one, as Electron does: the shell doesn't wait for it either way.

use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
};

/// Prints to the console this process was started from, unless its output already goes somewhere.
/// Call it before anything is printed.
pub fn use_parents() {
    let outputs = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
    // SAFETY: plain calls. The handles stay open as long as the process, which is what the standard
    // ones have to do.
    unsafe {
        let is_open = |output| {
            let handle = GetStdHandle(output);
            !handle.is_null() && handle != INVALID_HANDLE_VALUE
        };
        if outputs.into_iter().any(is_open) || AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
        for output in outputs {
            let (access, share) = (GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE);
            let console = CreateFileW(name.as_ptr(), access, share, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
            if console != INVALID_HANDLE_VALUE {
                SetStdHandle(output, console);
            }
        }
    }
}
