//! `setAsDefaultProtocolClient` and friends. Windows registers the scheme under
//! `HKCU\Software\Classes` (with `reg.exe`, as the registry's own tool); elsewhere Electron needs a
//! desktop file the app does not have, so these report `false`.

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

/// `deepLinkSet(scheme, exe, args)`: the command is `"<exe>" [args] "%1"`.
fn deep_link_set(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::Bool(imp::set(
        &text(&args, 0),
        &text(&args, 1),
        &text(&args, 2),
    )))
}

/// `deepLinkIsSet(scheme, exe)`: whether the scheme opens `exe`.
fn deep_link_is_set(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::Bool(imp::is_set(&text(&args, 0), &text(&args, 1))))
}

fn deep_link_remove(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::Bool(imp::remove(&text(&args, 0))))
}

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    fn key(scheme: &str) -> String {
        format!(r"HKCU\Software\Classes\{scheme}")
    }

    fn reg(args: &[&str]) -> bool {
        Command::new("reg")
            .args(args)
            .output()
            .is_ok_and(|out| out.status.success())
    }

    pub(super) fn set(scheme: &str, exe: &str, args: &str) -> bool {
        if scheme.is_empty() || scheme.contains(['\\', '/', ' ', '"']) {
            return false;
        }
        let key = key(scheme);
        let command_key = format!(r"{key}\shell\open\command");
        let extra = if args.is_empty() {
            String::new()
        } else {
            format!("{args} ")
        };
        // The value holds quotes, so it is passed as it must reach reg.exe's own parser.
        let value = format!("\\\"{exe}\\\" {extra}\\\"%1\\\"");
        let command_ok = Command::new("reg")
            .args(["add", &command_key, "/ve", "/f", "/d"])
            .raw_arg(format!("\"{value}\""))
            .output()
            .is_ok_and(|out| out.status.success());
        reg(&["add", &key, "/ve", "/d", &format!("URL:{scheme}"), "/f"])
            && reg(&["add", &key, "/v", "URL Protocol", "/d", "", "/f"])
            && command_ok
    }

    pub(super) fn is_set(scheme: &str, exe: &str) -> bool {
        let output = Command::new("reg")
            .args([
                "query",
                &format!(r"{}\shell\open\command", key(scheme)),
                "/ve",
            ])
            .output();
        match output {
            Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
                .to_lowercase()
                .contains(&exe.to_lowercase()),
            _ => false,
        }
    }

    pub(super) fn remove(scheme: &str) -> bool {
        !scheme.is_empty() && reg(&["delete", &key(scheme), "/f"])
    }
}

#[cfg(not(windows))]
mod imp {
    pub(super) fn set(_: &str, _: &str, _: &str) -> bool {
        false
    }

    pub(super) fn is_set(_: &str, _: &str) -> bool {
        false
    }

    pub(super) fn remove(_: &str) -> bool {
        false
    }
}
