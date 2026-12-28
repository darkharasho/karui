//! A packaged launch end to end: a renamed copy of `karui` with `resources/app` beside it, started
//! with no `--app-dir`. HOME and the XDG directories are temp ones.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(60);

fn case(extension: &str) -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/electron/app/packaged");
    std::fs::read_to_string(file.with_extension(extension)).unwrap().replace("\r\n", "\n")
}

/// A temp folder holding the installed app and a home of its own; removed when dropped.
struct Install {
    root: PathBuf,
    /// The install folder, named awkwardly on purpose.
    dir: PathBuf,
    exe: PathBuf,
}

impl Install {
    fn new(name: &str) -> Install {
        let root = std::env::temp_dir().join(format!("karui-packaged-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for sub in ["home", "config", "data", "cache", "run", "appdata"] {
            std::fs::create_dir_all(root.join(sub)).unwrap();
        }
        // What `current_exe` will say: with every symlink resolved. (Windows' `canonicalize`
        // gives a `\\?\` path, which it does not.)
        let root = if cfg!(windows) { root } else { root.canonicalize().unwrap() };
        let dir = root.join("dir with 'quote é");
        let app = dir.join("resources").join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("package.json"), r#"{"name":"packaged-fixture","version":"1.0.0","main":"main.js"}"#).unwrap();
        std::fs::write(app.join("main.js"), case("js")).unwrap();
        let exe = dir.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(env!("CARGO_BIN_EXE_karui"), &exe).unwrap();
        Install { root, dir, exe }
    }

    /// Runs `program` and returns its stdout (without the headless runner's last line) and stderr.
    fn run(&self, program: &Path, args: &[&str], env: &[(&str, &Path)]) -> (String, String) {
        let mut child = Command::new(program)
            .args(args)
            // So that a relative path to something in the install folder leads there.
            .current_dir(&self.dir)
            .env("HOME", self.root.join("home"))
            .env("USERPROFILE", self.root.join("home"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("XDG_RUNTIME_DIR", self.root.join("run"))
            .env("APPDATA", self.root.join("appdata"))
            .env("LOCALAPPDATA", self.root.join("appdata"))
            // Never the owner's session bus.
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .env_remove("KARUI_LAUNCHER")
            // The tests may themselves be run from inside an AppImage.
            .env_remove("APPIMAGE")
            .env_remove("APPDIR")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("running {program:?}: {e}"));
        // The output is a few lines, far less than a pipe holds.
        let deadline = Instant::now() + TIMEOUT;
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{program:?} {args:?} still running after {TIMEOUT:?}, killed");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let out = child.wait_with_output().unwrap();
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace("\r\n", "\n");
        let (stdout, stderr) = (text(&out.stdout), text(&out.stderr));
        assert!(out.status.success(), "{}\nstdout: {stdout}\nstderr: {stderr}", out.status);
        (stdout.replace("main-exited code=0\n", ""), stderr)
    }
}

#[cfg(target_os = "linux")]
impl Install {
    /// The `Exec` line of the desktop file registered for `scheme`.
    fn exec_line(&self, scheme: &str) -> String {
        let file = self.root.join(format!("data/applications/karui-packaged-fixture-{scheme}.desktop"));
        let entry = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{file:?}: {e}"));
        entry.lines().find(|l| l.starts_with("Exec=")).expect("an Exec line").to_owned()
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn expected() -> String {
    let out = case("out");
    if cfg!(target_os = "linux") {
        return out;
    }
    out.lines().filter(|l| !l.starts_with("registered") && !l.starts_with("is default")).map(|l| format!("{l}\n")).collect()
}

/// `app.relaunch()` starts the AppImage or the launcher again, not the executable in the mount.
#[cfg(target_os = "linux")]
fn relaunches(install: &Install) {
    let app = install.dir.join("resources/app/main.js");
    std::fs::write(&app, "const { app } = require('electron'); app.relaunch(JSON.parse(process.env.RELAUNCH)); app.exit();").unwrap();
    // Each stands in for the app: it writes down how it was started.
    let started = install.root.join("started");
    let stand_in = |name: &str| {
        use std::os::unix::fs::PermissionsExt;
        let file = install.root.join(name);
        let done = started.display();
        std::fs::write(&file, format!("#!/bin/sh\nprintf '%s|' {name} \"$@\" > '{done}.part'\nmv '{done}.part' '{done}'\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        file
    };
    let (appimage, launcher, other) = (stand_in("new.AppImage"), stand_in("launcher"), stand_in("other"));
    let in_appimage = [("APPIMAGE", appimage.as_path()), ("APPDIR", install.dir.as_path())];
    let behind_launcher = [("KARUI_LAUNCHER", launcher.as_path())];
    let other_exe = format!(r#"{{"execPath":"{}"}}"#, other.display());
    // The environment, what `relaunch` is given, and how the stand-in was started.
    type Case<'a> = (&'a [(&'a str, &'a Path)], &'a str, &'a str);
    let cases: [Case; 4] = [
        (&in_appimage, "null", "new.AppImage|--headless|nxm://a b|"),
        (&in_appimage, r#"{"args":["--updated"]}"#, "new.AppImage|--updated|"),
        (&in_appimage, &other_exe, "other|"),
        (&behind_launcher, "null", "launcher|--headless|nxm://a b|"),
    ];
    for (env, options, expected) in cases {
        let mut env = env.to_vec();
        env.push(("RELAUNCH", Path::new(options)));
        let (_, stderr) = install.run(&install.exe, &["--headless", "nxm://a b"], &env);
        let deadline = Instant::now() + TIMEOUT;
        while !started.exists() {
            assert!(Instant::now() < deadline, "{options}: nothing was started: {stderr}");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(std::fs::read_to_string(&started).unwrap(), expected, "{options}: {stderr}");
        std::fs::remove_file(&started).unwrap();
    }
    std::fs::write(&app, case("js")).unwrap();
}

/// A console program started from Explorer or a shortcut opens a console window beside the app's.
#[cfg(windows)]
#[test]
fn the_host_opens_no_console_window() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_karui")).unwrap();
    let header = u32::from_le_bytes(exe[0x3c..0x40].try_into().unwrap()) as usize;
    assert_eq!(&exe[header..header + 4], b"PE\0\0");
    // The optional header's `Subsystem`: 2 is a program with windows, 3 one for the console.
    assert_eq!(u16::from_le_bytes(exe[header + 92..header + 94].try_into().unwrap()), 2);
}

/// The programs an app starts have no console window either, as Electron 44 hides them whatever
/// `windowsHide` says: node_bindings.cc sets `kHideConsoleWindows`.
#[cfg(windows)]
#[test]
fn the_apps_children_open_no_console_window() {
    let install = Install::new("children");
    let main = r#"
        const { app } = require('electron')
        const { execFile, spawn, spawnSync } = require('node:child_process')
        const command = "Add-Type -Name C -Namespace K -MemberDefinition '[DllImport(\"kernel32\")] public static extern System.IntPtr GetConsoleWindow();'; 'window ' + [K.C]::GetConsoleWindow()"
        const args = ['-NoProfile', '-NonInteractive', '-EncodedCommand', Buffer.from(command, 'utf16le').toString('base64')]
        console.log('spawnSync', String(spawnSync('powershell.exe', args).stdout).trim())
        console.log('spawnSync shown', String(spawnSync('powershell.exe', args, { windowsHide: false }).stdout).trim())
        execFile('powershell.exe', args, (error, stdout) => {
          console.log('execFile', stdout.trim())
          const child = spawn('powershell.exe', args, { stdio: ['ignore', 'pipe', 'ignore'] })
          let said = ''
          child.stdout.on('data', (text) => { said += text })
          child.on('close', () => { console.log('spawn', said.trim()); app.exit() })
        })
    "#;
    std::fs::write(install.dir.join("resources/app/main.js"), main).unwrap();
    let (stdout, stderr) = install.run(&install.exe, &["--headless"], &[]);
    assert_eq!(stdout, "spawnSync window 0\nspawnSync shown window 0\nexecFile window 0\nspawn window 0\n", "{stderr}");
}

// One test for every launch: copying the binary while another thread starts it fails with
// "text file busy".
#[test]
fn a_renamed_host_runs_the_app_beside_it() {
    let install = Install::new("launch");

    // A desktop entry written for Electron passes `--no-sandbox`.
    let (stdout, stderr) = install.run(&install.exe, &["--headless", "--no-sandbox", "nxm://x"], &[]);
    assert_eq!(stdout, expected(), "{stderr}");
    assert!(stderr.contains(&format!("execPath={}\n", install.exe.display())), "{stderr}");
    #[cfg(target_os = "linux")]
    assert_eq!(install.exec_line("karui-test"), format!("Exec=\"{}\" %u", install.exe.display()));

    // Behind a launcher, `process.execPath` is the launcher; the resources stay with the host.
    let launcher = install.root.join("hml");
    let (stdout, stderr) = install.run(&install.exe, &["--headless", "nxm://x"], &[("KARUI_LAUNCHER", &launcher)]);
    assert_eq!(stdout, expected(), "{stderr}");
    assert!(stderr.contains(&format!("execPath={}\n", launcher.display())), "{stderr}");

    // Started through a symlink (the `hml` command), the app is still found.
    #[cfg(unix)]
    {
        let link = install.root.join("home/hml-command");
        std::os::unix::fs::symlink(&install.exe, &link).unwrap();
        let (stdout, stderr) = install.run(&link, &["--headless", "nxm://x"], &[]);
        assert_eq!(stdout, expected(), "{stderr}");
        assert!(stderr.contains(&format!("execPath={}\n", install.exe.display())), "{stderr}");
    }

    // Inside an AppImage the registered program is the AppImage: the executable is in a mount that
    // goes away with the app. `execPath` stays.
    #[cfg(target_os = "linux")]
    {
        let appimage = install.root.join("home/My \"HML\" 'beta' é.AppImage");
        std::fs::write(&appimage, "").unwrap();
        // The AppImage's mount, named through a symlink: the executable is inside it all the same.
        let mount = install.root.join("mount");
        std::os::unix::fs::symlink(&install.dir, &mount).unwrap();
        let env = [("APPIMAGE", appimage.as_path()), ("APPDIR", mount.as_path())];
        let (stdout, stderr) = install.run(&install.exe, &["--headless", "nxm://x"], &env);
        // `is default true` among these: the AppImage is what it looks for.
        assert_eq!(stdout, expected(), "{stderr}");
        assert!(stderr.contains(&format!("execPath={}\n", install.exe.display())), "{stderr}");
        // A desktop entry writes a quote as `\\"`.
        let quoted = appimage.to_str().unwrap().replace('"', r#"\\""#);
        assert_eq!(install.exec_line("karui-test"), format!("Exec=\"{quoted}\" %u"));
        let own = format!("Exec=\"{}\" %u", install.exe.display());
        assert_eq!(install.exec_line("karui-explicit"), own);

        // `APPIMAGE` and `APPDIR` are inherited by whatever an AppImage starts, a terminal or an
        // editor say, so they count only when the executable is in that `APPDIR`.
        let other = install.root.join("other-mount");
        // Its name is the start of the install folder's.
        let prefix = install.root.join("dir");
        for folder in [&other, &prefix] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let gone = install.root.join("gone.AppImage");
        let relative = Path::new("resources/app/package.json");
        let not_ours: [(&str, &Path, Option<&Path>); 6] = [
            ("another app's pair", &appimage, Some(&other)),
            ("no APPDIR", &appimage, None),
            ("an APPDIR that is not there", &appimage, Some(&gone)),
            ("a sibling of APPDIR", &appimage, Some(&prefix)),
            ("an AppImage that is not there", &gone, Some(&install.dir)),
            ("a relative AppImage", relative, Some(&install.dir)),
        ];
        for (what, appimage, appdir) in not_ours {
            std::fs::remove_dir_all(install.root.join("data/applications")).unwrap();
            let mut env = vec![("APPIMAGE", appimage)];
            env.extend(appdir.map(|dir| ("APPDIR", dir)));
            let (stdout, stderr) = install.run(&install.exe, &["--headless", "nxm://x"], &env);
            assert_eq!(stdout, expected(), "{what}: {stderr}");
            assert_eq!(install.exec_line("karui-test"), own, "{what}");
        }
    }

    #[cfg(target_os = "linux")]
    relaunches(&install);

    // An explicit `--app-dir` is an unpackaged launch, as before.
    let app = install.dir.join("resources").join("app");
    let appimage = app.join("package.json");
    let env = [("APPIMAGE", appimage.as_path()), ("APPDIR", install.dir.as_path())];
    let (stdout, stderr) = install.run(&install.exe, &["--headless", "--app-dir", app.to_str().unwrap(), "nxm://x"], &env);
    assert!(stdout.starts_with("isPackaged false\ndefaultApp false true\n"), "{stdout}\n{stderr}");
    assert!(stdout.contains("\nargv [\"<exe>\",\"<dir>/resources/app\",\"nxm://x\"]\n"), "{stdout}");
    // And an unpackaged launch ignores `APPIMAGE`.
    #[cfg(target_os = "linux")]
    {
        let exec = install.exec_line("karui-test");
        assert!(exec.starts_with(&format!("Exec=\"{}\" --app-dir ", install.exe.display())), "{exec}");
    }
}
