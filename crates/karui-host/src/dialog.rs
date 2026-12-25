//! `dialog.showOpenDialog` / `showSaveDialog`: Electron's options mapped onto GPUI's native path
//! pickers (the desktop portal on Linux), and the pickers' answers as `dialogResult` events.
//!
//! Gaps: GPUI's pickers take no `filters` (every file is offered), no `title` (the portal's own
//! "Open File" / "Open Folder" / "Save File" is shown) and no starting folder for an open
//! dialog. `buttonLabel` becomes the accept button's label; a save dialog's `defaultPath` gives
//! its folder and suggested name.

use std::path::{Path, PathBuf};

use gpui::PathPromptOptions;
use karui_electron::{DialogKind, UiEvent};
use serde_json::Value;

/// A file dialog to show, from a `showDialog` command.
#[derive(Clone, Debug)]
pub enum DialogRequest {
    Open { request_id: u32, options: PathPromptOptions },
    Save { request_id: u32, directory: PathBuf, suggested_name: Option<String> },
}

impl DialogRequest {
    /// Electron's dialog `options` for a dialog of `kind`. A save dialog without a `defaultPath`
    /// (or with a relative one) starts in `home`.
    pub fn from_electron(request_id: u32, kind: DialogKind, options: &Value, home: &Path) -> DialogRequest {
        match kind {
            DialogKind::Open => {
                let props: Vec<&str> = options
                    .get("properties")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let has = |p: &str| props.contains(&p);
                let directories = has("openDirectory");
                // Electron opens files when neither kind is asked for.
                let files = has("openFile") || !directories;
                let prompt = options.get("buttonLabel").and_then(Value::as_str).filter(|l| !l.is_empty());
                DialogRequest::Open {
                    request_id,
                    options: PathPromptOptions {
                        files,
                        directories,
                        multiple: has("multiSelections"),
                        prompt: prompt.map(|l| l.to_owned().into()),
                    },
                }
            }
            DialogKind::Save => {
                let default = options.get("defaultPath").and_then(Value::as_str).filter(|p| !p.is_empty());
                let (directory, suggested_name) = match default.map(Path::new) {
                    Some(path) if path.is_dir() => (path.to_owned(), None),
                    Some(path) => {
                        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                        let parent = path.parent().filter(|p| p.is_absolute()).map(Path::to_owned);
                        (parent.unwrap_or_else(|| home.to_owned()), name)
                    }
                    None => (home.to_owned(), None),
                };
                DialogRequest::Save { request_id, directory, suggested_name }
            }
        }
    }

    pub fn request_id(&self) -> u32 {
        match self {
            DialogRequest::Open { request_id, .. } | DialogRequest::Save { request_id, .. } => *request_id,
        }
    }
}

/// The answer to dialog `request_id` when nothing was chosen.
pub fn canceled(request_id: u32) -> UiEvent {
    UiEvent::DialogResult { request_id, canceled: true, file_paths: Vec::new(), file_path: None }
}

/// The answer to an open dialog: the chosen paths, or canceled (also when the picker failed).
pub fn open_result(request_id: u32, chosen: anyhow::Result<Option<Vec<PathBuf>>>) -> UiEvent {
    match chosen {
        Ok(Some(paths)) if !paths.is_empty() => UiEvent::DialogResult {
            request_id,
            canceled: false,
            file_paths: paths.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
            file_path: None,
        },
        Ok(_) => canceled(request_id),
        Err(err) => {
            eprintln!("karui: the file picker failed: {err:#}");
            canceled(request_id)
        }
    }
}

/// The answer to a save dialog: the chosen path, or canceled (also when the picker failed).
pub fn save_result(request_id: u32, chosen: anyhow::Result<Option<PathBuf>>) -> UiEvent {
    match chosen {
        Ok(Some(path)) => UiEvent::DialogResult {
            request_id,
            canceled: false,
            file_paths: Vec::new(),
            file_path: Some(path.to_string_lossy().into_owned()),
        },
        Ok(None) => canceled(request_id),
        Err(err) => {
            eprintln!("karui: the file picker failed: {err:#}");
            canceled(request_id)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn open(options: Value) -> PathPromptOptions {
        match DialogRequest::from_electron(7, DialogKind::Open, &options, Path::new("/home/u")) {
            DialogRequest::Open { request_id: 7, options } => options,
            other => panic!("{other:?}"),
        }
    }

    fn save(options: Value) -> (PathBuf, Option<String>) {
        match DialogRequest::from_electron(8, DialogKind::Save, &options, Path::new("/home/u")) {
            DialogRequest::Save { request_id: 8, directory, suggested_name } => (directory, suggested_name),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn open_files_multi_maps_to_a_multiple_file_picker() {
        let o = open(json!({"title": "Install", "properties": ["openFile", "multiSelections"], "filters": []}));
        assert!(o.files && !o.directories && o.multiple, "{o:?}");
        assert_eq!(o.prompt, None);
    }

    #[test]
    fn open_directory_maps_to_a_folder_picker() {
        let o = open(json!({"properties": ["openDirectory"], "buttonLabel": "Use folder"}));
        assert!(!o.files && o.directories && !o.multiple, "{o:?}");
        assert_eq!(o.prompt.as_deref(), Some("Use folder"));
    }

    #[test]
    fn open_without_properties_picks_one_file() {
        let o = open(json!({}));
        assert!(o.files && !o.directories && !o.multiple, "{o:?}");
    }

    #[test]
    fn save_default_path_gives_folder_and_name() {
        let dir = std::env::temp_dir();
        let file = dir.join("karui-dialog-test-profile.zip");
        assert_eq!(save(json!({"defaultPath": file.to_str()})), (dir.clone(), Some("karui-dialog-test-profile.zip".into())));
        // An existing folder: start there, no name.
        assert_eq!(save(json!({"defaultPath": dir.to_str()})), (dir, None));
        // A bare name: the home folder, with the name.
        assert_eq!(save(json!({"defaultPath": "export.zip"})), (PathBuf::from("/home/u"), Some("export.zip".into())));
        assert_eq!(save(json!({})), (PathBuf::from("/home/u"), None));
    }

    #[test]
    fn results_become_dialog_results() {
        assert_eq!(
            open_result(3, Ok(Some(vec![PathBuf::from("/a.zip"), PathBuf::from("/b.zip")]))),
            UiEvent::DialogResult { request_id: 3, canceled: false, file_paths: vec!["/a.zip".into(), "/b.zip".into()], file_path: None }
        );
        assert_eq!(open_result(3, Ok(None)), canceled(3));
        assert_eq!(open_result(3, Err(anyhow::anyhow!("no portal"))), canceled(3));
        assert_eq!(
            save_result(4, Ok(Some(PathBuf::from("/x.zip")))),
            UiEvent::DialogResult { request_id: 4, canceled: false, file_paths: vec![], file_path: Some("/x.zip".into()) }
        );
        assert_eq!(save_result(4, Ok(None)), canceled(4));
    }
}
