//! A page's `localStorage` file: `{ "key": "value", ... }`, written atomically.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use serde_json::Value;

/// Every window of the process saves through this lock: read, merge, write and rename are one step.
static SAVE_LOCK: Mutex<()> = Mutex::new(());
/// Makes each temporary file's name its own.
static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// How many times each store file has been written (a test diagnostic).
static WRITES: Mutex<Option<HashMap<PathBuf, usize>>> = Mutex::new(None);

/// How many times `path` has been written by this process.
pub fn file_writes(path: &Path) -> usize {
    WRITES.lock().unwrap().as_ref().and_then(|m| m.get(path).copied()).unwrap_or(0)
}

fn read(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(err) => return Err(err.to_string()),
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map
            .into_iter()
            .map(|(k, v)| match v {
                Value::String(v) => Ok((k, v)),
                _ => Err(format!("the value of {k:?} is not a string")),
            })
            .collect(),
        Ok(_) => Err("not a JSON object".into()),
        Err(err) => Err(err.to_string()),
    }
}

fn bad_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bad");
    path.with_file_name(name)
}

/// The store's items; a store that is corrupt or unreadable is renamed to `<name>.bad` and the
/// result is empty, with a warning.
pub fn load(path: &Path) -> (Vec<(String, String)>, Option<String>) {
    match read(path) {
        Ok(map) => (map.into_iter().collect(), None),
        Err(why) => {
            let bad = bad_path(path);
            let moved = match std::fs::rename(path, &bad) {
                Ok(()) => format!("moved to {}", bad.display()),
                Err(err) => format!("could not be moved aside: {err}"),
            };
            (Vec::new(), Some(format!("localStorage: {} is unusable ({why}); starting empty, the file {moved}", path.display())))
        }
    }
}

/// Applies `patch` (`{"clear": bool, "set": {k: v}, "remove": [k]}`) to what the file holds now,
/// so keys this page never touched keep another window's values, and writes the result through a
/// temporary file and a rename.
pub fn save(path: &Path, patch: &str) -> Result<(), String> {
    let patch: Value = serde_json::from_str(patch).map_err(|e| e.to_string())?;
    // An unreadable file is replaced: the page's own copy is the best there is.
    let _lock = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // A file that went bad mid-session is set aside, as at load, not silently overwritten.
    let mut map = match read(path) {
        Ok(map) => map,
        Err(_) => {
            let _ = std::fs::rename(path, bad_path(path));
            BTreeMap::new()
        }
    };
    if patch["clear"].as_bool() == Some(true) {
        map.clear();
    }
    if let Some(remove) = patch["remove"].as_array() {
        for key in remove.iter().filter_map(Value::as_str) {
            map.remove(key);
        }
    }
    if let Some(set) = patch["set"].as_object() {
        for (k, v) in set {
            if let Some(v) = v.as_str() {
                map.insert(k.clone(), v.to_owned());
            }
        }
    }
    let dir = path.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(format!(".{}.{}.tmp", std::process::id(), TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)));
    let tmp = path.with_file_name(tmp_name);
    let json = serde_json::to_string(&map).map_err(|e| e.to_string())?;
    let written = std::fs::write(&tmp, json).and_then(|()| std::fs::rename(&tmp, path));
    if let Err(err) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {err}", path.display()));
    }
    *WRITES.lock().unwrap().get_or_insert_with(HashMap::new).entry(path.to_owned()).or_insert(0) += 1;
    Ok(())
}
