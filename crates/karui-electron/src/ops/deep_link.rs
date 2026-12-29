//! `setAsDefaultProtocolClient` and friends. Windows registers the scheme under
//! `HKCU\Software\Classes` (with `reg.exe`, as the registry's own tool). Linux writes a desktop
//! file in `$XDG_DATA_HOME/applications` and makes it the scheme's default in
//! `$XDG_CONFIG_HOME/mimeapps.list`. macOS takes the scheme from the app bundle, so these report
//! `false` there.

use karui_js::{OpError, OpRegistry, OpState, OpValue};

pub(crate) fn register(registry: &mut OpRegistry) {
    registry.sync("deepLinkSet", deep_link_set);
    registry.sync("deepLinkIsSet", deep_link_is_set);
    registry.sync("deepLinkRemove", deep_link_remove);
}

fn text(args: &[OpValue], i: usize) -> String {
    match args.get(i) {
        Some(OpValue::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn list(args: &[OpValue], i: usize) -> Vec<String> {
    match args.get(i) {
        Some(OpValue::Array(items)) => (0..items.len()).map(|i| text(items, i)).collect(),
        _ => Vec::new(),
    }
}

/// Whether an argument of the registered command can stand unquoted: a plain flag.
#[cfg(any(windows, target_os = "linux", test))]
fn is_bare(arg: &str) -> bool {
    arg.starts_with('-')
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_=".contains(c))
}

/// `deepLinkSet(scheme, exe, args, appName)`: registers `"<exe>" <args> <the link>`.
fn deep_link_set(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::Bool(imp::set(
        &text(&args, 0),
        &text(&args, 1),
        &list(&args, 2),
        &text(&args, 3),
    )))
}

/// `deepLinkIsSet(scheme, exe, args, appName)`: whether the scheme opens this app. Windows: the
/// stored command is exactly the one `set` writes for `exe` and `args`. Linux: the scheme's
/// default is this app's own desktop file and it starts `exe`.
fn deep_link_is_set(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::Bool(imp::is_set(
        &text(&args, 0),
        &text(&args, 1),
        &list(&args, 2),
        &text(&args, 3),
    )))
}

/// `deepLinkRemove(scheme, exe, args, appName)`: takes the scheme away only from this app, as
/// Electron does (on Windows, when the stored command is exactly this app's).
fn deep_link_remove(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::Bool(imp::remove(
        &text(&args, 0),
        &text(&args, 1),
        &list(&args, 2),
        &text(&args, 3),
    )))
}

/// The Windows registry command, kept free of the registry so that every OS tests it.
#[cfg(any(windows, test))]
mod win_command {
    use super::is_bare;

    /// `arg` in quotes, as the C runtime reads it back.
    pub(super) fn quote(arg: &str) -> String {
        let mut out = String::from("\"");
        let mut backslashes = 0;
        for c in arg.chars() {
            if c == '"' {
                // Backslashes before a quote are doubled, and the quote gets its own.
                out.extend(std::iter::repeat_n('\\', backslashes + 1));
            }
            backslashes = if c == '\\' { backslashes + 1 } else { 0 };
            out.push(c);
        }
        out.extend(std::iter::repeat_n('\\', backslashes));
        out.push('"');
        out
    }

    /// The command `set` stores: `"<exe>" <args> "%1"`.
    pub(super) fn command(exe: &str, args: &[String]) -> String {
        let mut value = quote(exe);
        for arg in args {
            value.push(' ');
            if is_bare(arg) {
                value.push_str(arg);
            } else {
                value.push_str(&quote(arg));
            }
        }
        value.push_str(" \"%1\"");
        value
    }

    /// Whether the stored command is this app's: exactly what `set` writes, as Electron
    /// compares it (`browser_win.cc`). Another app, or another KarUI app on the same binary
    /// with its own `--app-dir`, is not this one.
    pub(super) fn is_this_app(stored: &str, exe: &str, args: &[String]) -> bool {
        stored == command(exe, args)
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use std::ptr;

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    use super::win_command::{command, is_this_app};

    fn key(scheme: &str) -> String {
        format!(r"HKCU\Software\Classes\{scheme}")
    }

    /// It is a console program, whose window would show beside the app's.
    fn reg(args: &[&str]) -> std::io::Result<std::process::Output> {
        Command::new("reg").args(args).creation_flags(CREATE_NO_WINDOW).output()
    }

    fn change(args: &[&str]) -> bool {
        reg(args).is_ok_and(|out| out.status.success())
    }

    pub(super) fn set(scheme: &str, exe: &str, args: &[String], _: &str) -> bool {
        if scheme.is_empty() || scheme.contains(['\\', '/', ' ', '"']) {
            return false;
        }
        let key = key(scheme);
        let command_key = format!(r"{key}\shell\open\command");
        let value = command(exe, args);
        // std escapes the value's own quotes the way reg.exe reads them.
        change(&["add", &key, "/ve", "/d", &format!("URL:{scheme}"), "/f"])
            && change(&["add", &key, "/v", "URL Protocol", "/d", "", "/f"])
            && change(&["add", &command_key, "/ve", "/d", &value, "/f"])
    }

    pub(super) fn is_set(scheme: &str, exe: &str, args: &[String], _: &str) -> bool {
        if scheme.is_empty() || scheme.contains(['\\', '/', ' ', '"']) {
            return false;
        }
        stored(scheme).is_some_and(|command| is_this_app(&command, exe, args))
    }

    /// The command stored for the scheme. Not by `reg query`, which writes it in the console's code
    /// page: a user's name with an accent in it would not come back as it is.
    fn stored(scheme: &str) -> Option<String> {
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let key = wide(&format!(r"Software\Classes\{scheme}\shell\open\command"));
        // Longer than any command line.
        let mut value = vec![0u16; 32768];
        let mut bytes = (value.len() * 2) as u32;
        // SAFETY: the key is NUL-terminated, a null name is the default value, and the call writes
        // at most `bytes` into `value` and sets it to what it wrote.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                ptr::null(),
                RRF_RT_REG_SZ,
                ptr::null_mut(),
                value.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        value.truncate(bytes as usize / 2);
        String::from_utf16(value.strip_suffix(&[0]).unwrap_or(&value)).ok()
    }

    /// Deletes the scheme's key only when it opens this app, so another app's handler is left
    /// alone. As in Electron, a scheme that isn't this app's is a success: there is nothing to
    /// remove.
    pub(super) fn remove(scheme: &str, exe: &str, args: &[String], app: &str) -> bool {
        if scheme.is_empty() || scheme.contains(['\\', '/', ' ', '"']) {
            return false;
        }
        !is_set(scheme, exe, args, app) || change(&["delete", &key(scheme), "/f"])
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};

    use super::is_bare;

    const SECTION: &str = "[Default Applications]";

    /// `$<var>` if it is absolute, else `<home>/<fallback>` (the XDG base directory rules).
    fn base(var: &str, fallback: &str) -> Option<PathBuf> {
        let absolute =
            |dir: std::ffi::OsString| Some(PathBuf::from(dir)).filter(|d| d.is_absolute());
        std::env::var_os(var)
            .and_then(absolute)
            .or_else(|| Some(std::env::var_os("HOME").and_then(absolute)?.join(fallback)))
    }

    fn applications() -> Option<PathBuf> {
        Some(base("XDG_DATA_HOME", ".local/share")?.join("applications"))
    }

    fn mimeapps() -> Option<PathBuf> {
        Some(base("XDG_CONFIG_HOME", ".config")?.join("mimeapps.list"))
    }

    /// A URI scheme (RFC 3986): nothing that could add a line or a key to `mimeapps.list`.
    fn is_scheme(scheme: &str) -> bool {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    }

    fn mime_key(scheme: &str) -> String {
        format!("x-scheme-handler/{scheme}")
    }

    /// `karui-<app name>-<scheme>.desktop`, with anything awkward in a file id replaced.
    fn file_name(app: &str, scheme: &str) -> String {
        let app: String = app
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "._-".contains(c) {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        format!("karui-{app}-{scheme}.desktop")
    }

    /// One quoted argument of an `Exec` line: escaped for the quotes, then as a desktop file
    /// string (which doubles every backslash), with `%` doubled so it is no field code.
    fn quote(arg: &str) -> String {
        let mut out = String::from("\"");
        for c in arg.chars() {
            match c {
                '\\' => out.push_str(r"\\\\"),
                '"' | '`' | '$' => {
                    out.push_str(r"\\");
                    out.push(c);
                }
                '%' => out.push_str("%%"),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    /// The program of an `Exec` value: what [`quote`] wrote, or a bare first word.
    fn program(exec: &str) -> Option<String> {
        // The string escapes come off first, then the quoting.
        let mut value = String::new();
        let mut chars = exec.chars();
        while let Some(c) = chars.next() {
            value.push(if c == '\\' { chars.next()? } else { c });
        }
        let Some(quoted) = value.strip_prefix('"') else {
            return value
                .split_whitespace()
                .next()
                .map(|w| w.replace("%%", "%"));
        };
        let mut out = String::new();
        let mut chars = quoted.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(out.replace("%%", "%")),
                '\\' => out.push(chars.next()?),
                c => out.push(c),
            }
        }
        None
    }

    /// The text of `mimeapps.list` (empty if there is none). `None` if it can't be read, so that
    /// it is never overwritten.
    fn read_list(path: &Path) -> Option<String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(err) if err.kind() == ErrorKind::NotFound => Some(String::new()),
            Err(_) => None,
        }
    }

    /// Replaces the file in one step, through a symlink if it is one.
    fn write_list(path: &Path, text: &str) -> std::io::Result<()> {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = path.with_extension(format!("list.karui-{}", std::process::id()));
        std::fs::write(&temp, text)?;
        if let Ok(meta) = std::fs::metadata(&path) {
            let _ = std::fs::set_permissions(&temp, meta.permissions());
        }
        std::fs::rename(&temp, &path).inspect_err(|_| {
            let _ = std::fs::remove_file(&temp);
        })
    }

    /// The lines of `list`, each with whether it sets `key` under `[Default Applications]`.
    fn lines<'a>(list: &'a str, key: &'a str) -> impl Iterator<Item = (&'a str, Option<&'a str>)> {
        let mut inside = false;
        list.split_inclusive('\n').map(move |line| {
            if line.trim_start().starts_with('[') {
                inside = line.trim() == SECTION;
            }
            let value = line
                .split_once('=')
                .filter(|(k, _)| inside && k.trim() == key)
                .map(|(_, v)| v.trim());
            (line, value)
        })
    }

    /// The first desktop file `key` is set to.
    fn default_of<'a>(list: &'a str, key: &'a str) -> Option<&'a str> {
        lines(list, key).find_map(|(_, value)| value?.split(';').next().filter(|v| !v.is_empty()))
    }

    /// `list` with `key=value` under `[Default Applications]`; every other line is kept.
    fn with_default(list: &str, key: &str, value: &str) -> String {
        let entry = format!("{key}={value}\n");
        let mut had = lines(list, key).any(|(_, v)| v.is_some());
        let mut out = String::new();
        let mut written = false;
        for (line, old) in lines(list, key) {
            if old.is_some() {
                if had {
                    out.push_str(&entry);
                    (had, written) = (false, true);
                }
                continue;
            }
            out.push_str(line);
            if !had && !written && line.trim() == SECTION {
                if !line.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&entry);
                written = true;
            }
        }
        if !written {
            if !out.is_empty() {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push('\n');
            }
            out.push_str(&format!("{SECTION}\n{entry}"));
        }
        out
    }

    /// `list` with `file` taken out of what `key` is set to under `[Default Applications]`. The
    /// line goes when no other value is left.
    fn without_default(list: &str, key: &str, file: &str) -> String {
        lines(list, key)
            .map(|(line, value)| {
                let Some(value) = value.filter(|v| v.split(';').any(|f| f == file)) else {
                    return line.to_owned();
                };
                let rest: Vec<&str> = value
                    .split(';')
                    .filter(|f| !f.is_empty() && *f != file)
                    .collect();
                if rest.is_empty() {
                    return String::new();
                }
                let semicolon = if value.ends_with(';') { ";" } else { "" };
                let end = &line[line.trim_end_matches(['\r', '\n']).len()..];
                format!("{key}={}{semicolon}{end}", rest.join(";"))
            })
            .collect()
    }

    pub(super) fn set(scheme: &str, exe: &str, args: &[String], app: &str) -> bool {
        let mut words = std::iter::once(exe).chain(args.iter().map(String::as_str));
        if !is_scheme(scheme) || words.any(|w| w.contains(char::is_control)) {
            return false;
        }
        let (Some(applications), Some(list_path)) = (applications(), mimeapps()) else {
            return false;
        };
        let Some(list) = read_list(&list_path) else {
            return false;
        };
        let mut exec = quote(exe);
        for arg in args {
            exec.push(' ');
            if is_bare(arg) {
                exec.push_str(arg);
            } else {
                exec.push_str(&quote(arg));
            }
        }
        let name: String = app
            .chars()
            .filter(|c| !c.is_control() && *c != '\\')
            .collect();
        let key = mime_key(scheme);
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName={name}\nNoDisplay=true\nExec={exec} %u\nMimeType={key};\n"
        );
        let file = file_name(app, scheme);
        std::fs::create_dir_all(&applications).is_ok()
            && std::fs::write(applications.join(&file), entry).is_ok()
            && write_list(&list_path, &with_default(&list, &key, &file)).is_ok()
    }

    pub(super) fn is_set(scheme: &str, exe: &str, _: &[String], app: &str) -> bool {
        match (applications(), mimeapps()) {
            (Some(applications), Some(list)) => is_set_in(&applications, &list, scheme, exe, app),
            _ => false,
        }
    }

    /// Whether the scheme's default is this app's own desktop file and that starts `exe`. Apps
    /// share the `karui` binary, so the program alone would not tell them apart.
    fn is_set_in(applications: &Path, list: &Path, scheme: &str, exe: &str, app: &str) -> bool {
        let handles = || {
            let list = read_list(list)?;
            let file = file_name(app, scheme);
            if default_of(&list, &mime_key(scheme))? != file {
                return Some(false);
            }
            let entry = std::fs::read_to_string(applications.join(file)).ok()?;
            let exec = entry.lines().find_map(|l| l.strip_prefix("Exec="))?;
            Some(program(exec)? == exe)
        };
        is_scheme(scheme) && handles().unwrap_or(false)
    }

    pub(super) fn remove(scheme: &str, _: &str, _: &[String], app: &str) -> bool {
        match (applications(), mimeapps()) {
            (Some(applications), Some(list)) => remove_in(&applications, &list, scheme, app),
            _ => false,
        }
    }

    /// Removes this app's registration. Another program's handler for the scheme, another KarUI
    /// app's included, is left alone.
    fn remove_in(applications: &Path, list_path: &Path, scheme: &str, app: &str) -> bool {
        let remove = || {
            let list = read_list(list_path)?;
            let key = mime_key(scheme);
            let file = file_name(app, scheme);
            if default_of(&list, &key)? != file {
                return None;
            }
            write_list(list_path, &without_default(&list, &key, &file)).ok()?;
            match std::fs::remove_file(applications.join(file)) {
                Err(err) if err.kind() != ErrorKind::NotFound => None,
                _ => Some(()),
            }
        };
        is_scheme(scheme) && remove().is_some()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const KEY: &str = "x-scheme-handler/nxm";

        #[test]
        fn default_is_set_and_removed_keeping_other_lines() {
            let other = "[Added Associations]\nx-scheme-handler/nxm=a.desktop;\n\n[Default Applications]\ntext/html=b.desktop\n";
            let set = with_default(other, KEY, "k.desktop");
            assert_eq!(
                set,
                other.replace(
                    "tions]\ntext",
                    "tions]\nx-scheme-handler/nxm=k.desktop\ntext"
                )
            );
            assert_eq!(default_of(&set, KEY), Some("k.desktop"));
            assert_eq!(without_default(&set, KEY, "k.desktop"), other);
            let replaced = with_default(&set, KEY, "l.desktop");
            assert_eq!(replaced, set.replace("=k.desktop", "=l.desktop"));
        }

        #[test]
        fn removing_keeps_the_other_values() {
            let list = format!("{SECTION}\r\n{KEY}=k.desktop;other.desktop;\r\nfoo=bar\r\n");
            assert_eq!(
                without_default(&list, KEY, "k.desktop"),
                format!("{SECTION}\r\n{KEY}=other.desktop;\r\nfoo=bar\r\n")
            );
            let alone = format!("{SECTION}\n{KEY}=k.desktop;\n");
            assert_eq!(
                without_default(&alone, KEY, "k.desktop"),
                format!("{SECTION}\n")
            );
        }

        #[test]
        fn another_app_on_the_same_binary_is_not_this_one() {
            let dir =
                std::env::temp_dir().join(format!("karui-deep-link-apps-{}", std::process::id()));
            assert!(dir.is_absolute(), "{dir:?}");
            let _ = std::fs::remove_dir_all(&dir);
            let list = dir.join("mimeapps.list");
            let exe = "/opt/karui";
            let file = file_name("first", "nxm");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(&file), format!("Exec={} %u\n", quote(exe))).unwrap();
            std::fs::write(&list, with_default("", KEY, &file)).unwrap();

            assert!(is_set_in(&dir, &list, "nxm", exe, "first"));
            assert!(!is_set_in(&dir, &list, "nxm", exe, "second"));
            assert!(!remove_in(&dir, &list, "nxm", "second"));
            assert!(dir.join(&file).exists());
            assert!(is_set_in(&dir, &list, "nxm", exe, "first"));
            assert!(remove_in(&dir, &list, "nxm", "first"));
            assert!(!dir.join(&file).exists());
            assert!(!is_set_in(&dir, &list, "nxm", exe, "first"));
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn a_missing_section_is_added() {
            let entry = format!("{SECTION}\n{KEY}=k.desktop\n");
            assert_eq!(with_default("", KEY, "k.desktop"), entry);
            let other = "[Added Associations]\nfoo=bar";
            assert_eq!(
                with_default(other, KEY, "k.desktop"),
                format!("{other}\n\n{entry}")
            );
        }

        #[test]
        fn an_awkward_program_path_reads_back() {
            let exe = r#"/opt/a b/$x`y"z\w%u/karui"#;
            assert_eq!(
                program(&format!("{} --app-dir %u", quote(exe))),
                Some(exe.to_owned())
            );
            assert_eq!(quote(r"a\b$"), r#""a\\\\b\\$""#);
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    pub(super) fn set(_: &str, _: &str, _: &[String], _: &str) -> bool {
        false
    }

    pub(super) fn is_set(_: &str, _: &str, _: &[String], _: &str) -> bool {
        false
    }

    pub(super) fn remove(_: &str, _: &str, _: &[String], _: &str) -> bool {
        false
    }
}

#[cfg(test)]
mod win_command_tests {
    use super::win_command::{command, is_this_app};

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|a| (*a).to_owned()).collect()
    }

    const EXE: &str = r"C:\Program Files\KarUI\karui.exe";

    #[test]
    fn the_command_set_writes() {
        assert_eq!(
            command(EXE, &args(&["--app-dir", r"C:\apps\hml"])),
            r#""C:\Program Files\KarUI\karui.exe" --app-dir "C:\apps\hml" "%1""#
        );
        assert_eq!(
            command(EXE, &args(&[r#"a "b"\"#])),
            r#""C:\Program Files\KarUI\karui.exe" "a \"b\"\\" "%1""#
        );
    }

    #[test]
    fn this_apps_own_command_matches() {
        let list = args(&["--app-dir", r"C:\apps\hml"]);
        assert!(is_this_app(&command(EXE, &list), EXE, &list));
    }

    #[test]
    fn another_app_on_the_same_binary_is_not_this_one() {
        let ours = args(&["--app-dir", r"C:\apps\hml"]);
        let theirs = args(&["--app-dir", r"C:\apps\other"]);
        assert!(!is_this_app(&command(EXE, &theirs), EXE, &ours));
    }

    #[test]
    fn a_command_that_only_mentions_the_exe_is_not_this_one() {
        let list = args(&["--app-dir", r"C:\apps\hml"]);
        // Electron HML's own handler, and a wrapper that names our path.
        let electron = r#""C:\Users\me\AppData\Local\Programs\HML\HML.exe" "%1""#;
        let wrapper = format!(r#""C:\wrap.exe" {} "%1""#, command(EXE, &list));
        assert!(!is_this_app(electron, EXE, &list));
        assert!(!is_this_app(&wrapper, EXE, &list));
    }

    #[test]
    fn the_match_is_exact_not_case_folded() {
        let list = args(&["--app-dir", r"C:\apps\hml"]);
        let upper = command(&EXE.to_uppercase(), &list);
        assert!(!is_this_app(&upper, EXE, &list));
    }
}

#[cfg(all(windows, test))]
mod registry_tests {
    use super::imp::{is_set, remove, set};

    /// A user's folder has the user's name in it. The scheme is this run's own.
    #[test]
    fn a_program_in_a_folder_with_any_name_is_known_again() {
        let scheme = format!("karui-test-any-name-{}", std::process::id());
        let mut wrong = Vec::new();
        for exe in ["C:\\Users\\Jos\u{e9}\\hml.exe", "C:\\\u{65e5}\u{672c}\\It's a\\hml.exe"] {
            let (set, known) = (set(&scheme, exe, &[], ""), is_set(&scheme, exe, &[], ""));
            let removed = remove(&scheme, exe, &[], "") && !is_set(&scheme, exe, &[], "");
            if !(set && known && removed) {
                wrong.push((exe, set, known, removed));
            }
        }
        let left = std::process::Command::new("reg")
            .args(["delete", &format!(r"HKCU\Software\Classes\{scheme}"), "/f"])
            .output();
        assert!(wrong.is_empty(), "(program, set, known, removed): {wrong:?}");
        assert!(!left.unwrap().status.success(), "remove left the scheme");
    }
}
