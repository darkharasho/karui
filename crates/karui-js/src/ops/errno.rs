//! `std::io::Error` -> Node's system error code, errno and description (libuv's names and
//! `uv_strerror` texts). `errno` is libuv's number: the negated errno on POSIX, and libuv's own
//! `UV__E*` values on Windows (from `uv/errno.h`).
//!
//! On POSIX every `UV_E*` code libuv knows is recognised (`UV_ERRNO_MAP` in `uv.h`, less the
//! `EAI_*` resolver codes and `EOF`, which are not errnos). Any other errno is reported the way
//! libuv reports it: code and description `Unknown system error -N`, errno `-N`. On Windows a
//! Win32 or Winsock error libuv does not translate is `UNKNOWN` (-4094), `unknown error`.

use std::io;

pub(super) struct SysError {
    pub code: String,
    pub errno: i32,
    pub message: String,
}

/// `$code $uv_windows $message`, optionally behind a `cfg` naming the Unix targets whose libc has
/// the errno. A code without its errno on a Unix target is never produced there, as with libuv.
macro_rules! table {
    ($($(#[cfg($($cfg:tt)*)])? $code:ident $uv_windows:literal $message:literal;)*) => {
        /// libuv's description of `code`.
        fn message_for(code: &str) -> Option<&'static str> {
            match code {
                $(stringify!($code) => Some($message),)*
                _ => None,
            }
        }

        /// The code for a raw errno, as libuv names it.
        #[cfg(unix)]
        fn code_for_os_error(raw: i32) -> Option<&'static str> {
            match raw {
                $($(#[cfg($($cfg)*)])? libc::$code => Some(stringify!($code)),)*
                _ => None,
            }
        }

        /// libuv's errno for `code`: the negated errno.
        #[cfg(unix)]
        fn errno_for(code: &str) -> Option<i32> {
            match code {
                $($(#[cfg($($cfg)*)])? stringify!($code) => Some(-libc::$code),)*
                _ => None,
            }
        }

        /// libuv's errno for `code`: its own `UV__E*` value.
        #[cfg(not(unix))]
        fn errno_for(code: &str) -> Option<i32> {
            match code {
                $(stringify!($code) => Some($uv_windows),)*
                _ => None,
            }
        }
    };
}

table! {
    E2BIG -4093 "argument list too long";
    EACCES -4092 "permission denied";
    EADDRINUSE -4091 "address already in use";
    EADDRNOTAVAIL -4090 "address not available";
    EAFNOSUPPORT -4089 "address family not supported";
    EAGAIN -4088 "resource temporarily unavailable";
    EALREADY -4084 "connection already in progress";
    EBADF -4083 "bad file descriptor";
    EBUSY -4082 "resource busy or locked";
    ECANCELED -4081 "operation canceled";
    #[cfg(any())]
    ECHARSET -4080 "invalid Unicode character";
    ECONNABORTED -4079 "software caused connection abort";
    ECONNREFUSED -4078 "connection refused";
    ECONNRESET -4077 "connection reset by peer";
    EDESTADDRREQ -4076 "destination address required";
    EEXIST -4075 "file already exists";
    EFAULT -4074 "bad address in system call argument";
    EFBIG -4036 "file too large";
    EHOSTDOWN -4031 "host is down";
    EHOSTUNREACH -4073 "host is unreachable";
    EILSEQ -4027 "illegal byte sequence";
    EINTR -4072 "interrupted system call";
    EINVAL -4071 "invalid argument";
    EIO -4070 "i/o error";
    EISCONN -4069 "socket is already connected";
    EISDIR -4068 "illegal operation on a directory";
    ELOOP -4067 "too many symbolic links encountered";
    EMFILE -4066 "too many open files";
    EMLINK -4032 "too many links";
    EMSGSIZE -4065 "message too long";
    ENAMETOOLONG -4064 "name too long";
    ENETDOWN -4063 "network is down";
    ENETUNREACH -4062 "network is unreachable";
    ENFILE -4061 "file table overflow";
    ENOBUFS -4060 "no buffer space available";
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    ENODATA -4024 "no data available";
    ENODEV -4059 "no such device";
    ENOENT -4058 "no such file or directory";
    ENOEXEC -4022 "exec format error";
    ENOMEM -4057 "not enough memory";
    #[cfg(any(target_os = "linux", target_os = "android"))]
    ENONET -4056 "machine is not on the network";
    ENOPROTOOPT -4035 "protocol not available";
    ENOSPC -4055 "no space left on device";
    ENOSYS -4054 "function not implemented";
    ENOTCONN -4053 "socket is not connected";
    ENOTDIR -4052 "not a directory";
    ENOTEMPTY -4051 "directory not empty";
    ENOTSOCK -4050 "socket operation on non-socket";
    ENOTSUP -4049 "operation not supported on socket";
    ENOTTY -4029 "inappropriate ioctl for device";
    ENXIO -4033 "no such device or address";
    // libuv's end of file, not an errno; Windows' ERROR_BROKEN_PIPE.
    #[cfg(any())]
    EOF -4095 "end of file";
    EOVERFLOW -4026 "value too large for defined data type";
    EPERM -4048 "operation not permitted";
    EPIPE -4047 "broken pipe";
    EPROTO -4046 "protocol error";
    EPROTONOSUPPORT -4045 "protocol not supported";
    EPROTOTYPE -4044 "protocol wrong type for socket";
    ERANGE -4034 "result too large";
    #[cfg(any(target_os = "linux", target_os = "android"))]
    EREMOTEIO -4030 "remote I/O error";
    EROFS -4043 "read-only file system";
    ESHUTDOWN -4042 "cannot send after transport endpoint shutdown";
    ESOCKTNOSUPPORT -4025 "socket type not supported";
    ESPIPE -4041 "invalid seek";
    ESRCH -4040 "no such process";
    ETIMEDOUT -4039 "connection timed out";
    ETXTBSY -4038 "text file is busy";
    #[cfg(target_vendor = "apple")]
    EFTYPE -4028 "inappropriate file type or format";
    #[cfg(any(target_os = "linux", target_os = "android"))]
    EUNATCH -4023 "protocol driver not attached";
    EXDEV -4037 "cross-device link not permitted";
}

/// The code for a Win32 or Winsock error number: libuv v1.52.1's `uv_translate_sys_error`
/// (`src/win/error.c`), the libuv in Node v24.22.3, case for case. `None` is libuv's
/// `UV_UNKNOWN`. A plain function, so it is tested on every platform.
#[cfg_attr(unix, allow(dead_code))]
fn win32_code(raw: i32) -> Option<&'static str> {
    Some(match raw {
        208 => "E2BIG",                 // ERROR_META_EXPANSION_TOO_LONG
        10013 | 740 | 1920 => "EACCES", // WSAEACCES, ELEVATION_REQUIRED, CANT_ACCESS_FILE
        1227 | 10048 => "EADDRINUSE",   // ADDRESS_ALREADY_ASSOCIATED, WSAEADDRINUSE
        10049 => "EADDRNOTAVAIL",       // WSAEADDRNOTAVAIL
        10047 => "EAFNOSUPPORT",        // WSAEAFNOSUPPORT
        10035 | 232 => "EAGAIN",        // WSAEWOULDBLOCK, NO_DATA
        10037 => "EALREADY",            // WSAEALREADY
        1004 | 6 => "EBADF",            // INVALID_FLAGS, INVALID_HANDLE
        33 | 231 | 32 => "EBUSY",       // LOCK_VIOLATION, PIPE_BUSY, SHARING_VIOLATION
        995 | 10004 => "ECANCELED",     // OPERATION_ABORTED, WSAEINTR
        1113 => "ECHARSET",             // NO_UNICODE_TRANSLATION
        1236 | 10053 => "ECONNABORTED", // CONNECTION_ABORTED, WSAECONNABORTED
        1225 | 10061 => "ECONNREFUSED", // CONNECTION_REFUSED, WSAECONNREFUSED
        64 | 10054 => "ECONNRESET",     // NETNAME_DELETED, WSAECONNRESET
        183 | 80 => "EEXIST",           // ALREADY_EXISTS, FILE_EXISTS
        998 | 10014 => "EFAULT",        // NOACCESS, WSAEFAULT
        193 => "EFTYPE",                // BAD_EXE_FORMAT
        1232 | 10065 => "EHOSTUNREACH", // HOST_UNREACHABLE, WSAEHOSTUNREACH
        // INSUFFICIENT_BUFFER, INVALID_DATA, INVALID_PARAMETER, SYMLINK_NOT_SUPPORTED, WSAEINVAL,
        // WSAEPFNOSUPPORT
        122 | 13 | 87 | 1464 | 10022 | 10046 => "EINVAL",
        // BEGINNING_OF_MEDIA, BUS_RESET, CRC, DEVICE_DOOR_OPEN, DEVICE_REQUIRES_CLEANING,
        // DISK_CORRUPT, EOM_OVERFLOW, FILEMARK_DETECTED, GEN_FAILURE, INVALID_BLOCK_LENGTH,
        // IO_DEVICE, NO_DATA_DETECTED, NO_SIGNAL_SENT, OPEN_FAILED, SETMARK_DETECTED,
        // SIGNAL_REFUSED
        1102 | 1111 | 23 | 1166 | 1165 | 1393 | 1129 | 1101 | 31 | 1106 | 1117 | 1104 | 205
        | 110 | 1103 | 156 => "EIO",
        10056 => "EISCONN",            // WSAEISCONN
        1 => "EISDIR",                 // INVALID_FUNCTION
        1921 => "ELOOP",               // CANT_RESOLVE_FILENAME
        4 | 10024 => "EMFILE",         // TOO_MANY_OPEN_FILES, WSAEMFILE
        10040 => "EMSGSIZE",           // WSAEMSGSIZE
        111 | 206 => "ENAMETOOLONG",   // BUFFER_OVERFLOW, FILENAME_EXCED_RANGE
        1231 | 10051 => "ENETUNREACH", // NETWORK_UNREACHABLE, WSAENETUNREACH
        10055 => "ENOBUFS",            // WSAENOBUFS
        // BAD_PATHNAME, DIRECTORY, ENVVAR_NOT_FOUND, FILE_NOT_FOUND, INVALID_NAME, INVALID_DRIVE,
        // INVALID_REPARSE_DATA, MOD_NOT_FOUND, PATH_NOT_FOUND, WSAHOST_NOT_FOUND, WSANO_DATA
        161 | 267 | 203 | 2 | 123 | 15 | 4392 | 126 | 3 | 11001 | 11004 => "ENOENT",
        8 | 14 => "ENOMEM", // NOT_ENOUGH_MEMORY, OUTOFMEMORY
        // CANNOT_MAKE, DISK_FULL, EA_TABLE_FULL, END_OF_MEDIA, HANDLE_DISK_FULL
        82 | 112 | 277 | 1100 | 39 => "ENOSPC",
        2250 | 10057 => "ENOTCONN",   // NOT_CONNECTED, WSAENOTCONN
        145 => "ENOTEMPTY",           // DIR_NOT_EMPTY
        10038 => "ENOTSOCK",          // WSAENOTSOCK
        50 => "ENOTSUP",              // NOT_SUPPORTED
        109 => "EOF",                 // BROKEN_PIPE
        5 | 1314 => "EPERM",          // ACCESS_DENIED, PRIVILEGE_NOT_HELD
        230 | 233 | 10058 => "EPIPE", // BAD_PIPE, PIPE_NOT_CONNECTED, WSAESHUTDOWN
        10043 => "EPROTONOSUPPORT",   // WSAEPROTONOSUPPORT
        19 => "EROFS",                // WRITE_PROTECT
        10044 => "ESOCKTNOSUPPORT",   // WSAESOCKTNOSUPPORT
        121 | 10060 => "ETIMEDOUT",   // SEM_TIMEOUT, WSAETIMEDOUT
        17 => "EXDEV",                // NOT_SAME_DEVICE
        _ => return None,
    })
}

#[cfg(not(unix))]
fn code_for_os_error(raw: i32) -> Option<&'static str> {
    win32_code(raw)
}

/// The code for an error without an OS error number (made from an `ErrorKind`).
fn code_for_kind(kind: io::ErrorKind) -> Option<&'static str> {
    use io::ErrorKind::*;
    Some(match kind {
        NotFound => "ENOENT",
        PermissionDenied => "EACCES",
        AlreadyExists => "EEXIST",
        ConnectionRefused => "ECONNREFUSED",
        ConnectionReset => "ECONNRESET",
        ConnectionAborted => "ECONNABORTED",
        NotConnected => "ENOTCONN",
        AddrInUse => "EADDRINUSE",
        AddrNotAvailable => "EADDRNOTAVAIL",
        BrokenPipe => "EPIPE",
        WouldBlock => "EAGAIN",
        InvalidInput => "EINVAL",
        TimedOut => "ETIMEDOUT",
        Interrupted => "EINTR",
        Unsupported => "ENOTSUP",
        OutOfMemory => "ENOMEM",
        NotADirectory => "ENOTDIR",
        IsADirectory => "EISDIR",
        DirectoryNotEmpty => "ENOTEMPTY",
        ReadOnlyFilesystem => "EROFS",
        StorageFull => "ENOSPC",
        FileTooLarge => "EFBIG",
        ResourceBusy => "EBUSY",
        CrossesDevices => "EXDEV",
        TooManyLinks => "EMLINK",
        InvalidFilename => "ENAMETOOLONG",
        HostUnreachable => "EHOSTUNREACH",
        NetworkUnreachable => "ENETUNREACH",
        NetworkDown => "ENETDOWN",
        _ => return None,
    })
}

/// The system error libuv calls `code`. Panics if `code` is neither in the table nor a resolver
/// code below.
pub(super) fn known(code: &'static str) -> SysError {
    if let Some((errno, message)) = resolver_error(code) {
        return SysError {
            code: code.to_owned(),
            errno,
            message: message.to_owned(),
        };
    }
    SysError {
        code: code.to_owned(),
        errno: errno_for(code).expect("code is in the table"),
        message: message_for(code).expect("code is in the table").to_owned(),
    }
}

/// Resolver failures, which are not errnos: libuv's `UV_EAI_*` number (the same on every
/// platform) and `uv_strerror` text. Node names `EAI_NONAME` `ENOTFOUND`.
fn resolver_error(code: &str) -> Option<(i32, &'static str)> {
    Some(match code {
        "ENOTFOUND" => (-3008, "unknown node or service"),
        _ => return None,
    })
}

/// libuv's UV_UNKNOWN: `unknown error`, -4094 on every platform.
fn unknown(message: String) -> SysError {
    SysError {
        code: "UNKNOWN".to_owned(),
        errno: -4094,
        message,
    }
}

pub(super) fn describe(err: &io::Error) -> SysError {
    match err.raw_os_error() {
        Some(raw) => match code_for_os_error(raw) {
            Some(code) => known(code),
            // libuv passes errnos it has no name for through, as `Unknown system error -N`.
            #[cfg(unix)]
            None => {
                let text = format!("Unknown system error {}", -raw);
                SysError {
                    code: text.clone(),
                    errno: -raw,
                    message: text,
                }
            }
            #[cfg(not(unix))]
            None => unknown("unknown error".to_owned()),
        },
        None => match code_for_kind(err.kind()) {
            Some(code) => known(code),
            // Not an OS error (a Rust-made one): its own text is all there is to say.
            None => unknown(err.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every code the ops pass to `OpError::sys` (grep `OpError::sys("`), so none can panic.
    #[test]
    fn known_covers_the_codes_ops_raise() {
        for code in ["EBADF", "EINVAL", "ENOBUFS", "ENOSYS", "ESRCH"] {
            assert_eq!(known(code).code, code);
        }
        let dns = known("ENOTFOUND");
        assert_eq!(
            (dns.errno, dns.message.as_str()),
            (-3008, "unknown node or service")
        );
    }

    #[cfg(unix)]
    #[test]
    fn libuv_codes_beyond_the_common_ones() {
        for (raw, code, message) in [
            (libc::ENOTTY, "ENOTTY", "inappropriate ioctl for device"),
            (
                libc::EOVERFLOW,
                "EOVERFLOW",
                "value too large for defined data type",
            ),
            (libc::ENOEXEC, "ENOEXEC", "exec format error"),
            (
                libc::ESHUTDOWN,
                "ESHUTDOWN",
                "cannot send after transport endpoint shutdown",
            ),
            (libc::EILSEQ, "EILSEQ", "illegal byte sequence"),
        ] {
            let sys = describe(&io::Error::from_raw_os_error(raw));
            assert_eq!(
                (sys.code.as_str(), sys.errno, sys.message.as_str()),
                (code, -raw, message)
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_only_codes() {
        let sys = describe(&io::Error::from_raw_os_error(libc::EREMOTEIO));
        assert_eq!(
            (sys.code.as_str(), sys.errno),
            ("EREMOTEIO", -libc::EREMOTEIO)
        );
        let sys = describe(&io::Error::from_raw_os_error(libc::ENODATA));
        assert_eq!(sys.message, "no data available");
    }

    #[cfg(unix)]
    #[test]
    fn unknown_errno_is_passed_through_as_libuv_does() {
        let sys = describe(&io::Error::from_raw_os_error(libc::ENOTRECOVERABLE));
        let expected = format!("Unknown system error -{}", libc::ENOTRECOVERABLE);
        assert_eq!(sys.code, expected);
        assert_eq!(sys.errno, -libc::ENOTRECOVERABLE);
        assert_eq!(sys.message, expected);
        assert!(!sys.message.contains("os error"));
    }

    #[test]
    fn errors_without_an_os_number() {
        let sys = describe(&io::Error::from(io::ErrorKind::NotFound));
        assert_eq!(
            (sys.code.as_str(), sys.message.as_str()),
            ("ENOENT", "no such file or directory")
        );
        let sys = describe(&io::Error::other("custom failure"));
        assert_eq!(
            (sys.code.as_str(), sys.errno, sys.message.as_str()),
            ("UNKNOWN", -4094, "custom failure")
        );
    }

    #[test]
    fn windows_errors_translate_as_libuv_does() {
        for (raw, code) in [
            (2, "ENOENT"),
            (3, "ENOENT"),
            (267, "ENOENT"),
            (4392, "ENOENT"),
            (1464, "EINVAL"),
            (87, "EINVAL"),
            (1920, "EACCES"),
            (5, "EPERM"),
            (109, "EOF"),
            (232, "EAGAIN"),
            (1, "EISDIR"),
            (193, "EFTYPE"),
            (1113, "ECHARSET"),
            (10054, "ECONNRESET"),
        ] {
            assert_eq!(win32_code(raw), Some(code), "{raw}");
            assert!(message_for(code).is_some(), "{code}");
        }
        // Not in libuv's table: UV_UNKNOWN (readlink maps 4390 to EINVAL itself).
        assert_eq!(win32_code(4390), None);
        assert_eq!(win32_code(53), None);
    }

    #[test]
    fn every_code_has_an_errno_and_message() {
        for code in [
            "E2BIG", "EACCES", "ENOENT", "EXDEV", "EMLINK", "ENOTSUP", "ENOTTY", "ENOEXEC",
        ] {
            assert!(errno_for(code).is_some_and(|n| n < 0), "{code}");
            assert!(message_for(code).is_some(), "{code}");
        }
    }
}
