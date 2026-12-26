//! The commands the main process sends to the UI and the events the UI sends back. This is the
//! engine boundary: any host (Servo today, CEF later) implements the same loop.
//!
//! JS sends `{ type, ...fields }` objects; Rust sees these enums, through `serde` on a JSON tree.

use karui_js::{OpError, OpValue};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scheme {
    pub scheme: String,
    #[serde(default)]
    pub standard: bool,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub support_fetch_api: bool,
    #[serde(default)]
    pub cors_enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowOp {
    Show,
    Hide,
    Focus,
    Blur,
    Minimize,
    Maximize,
    Unmaximize,
    Restore,
    Close,
    Destroy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EditCommand {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DialogKind {
    Open,
    Save,
}

/// JS thread to UI thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UiCommand {
    RegisterSchemes {
        schemes: Vec<Scheme>,
    },
    Start {},
    CreateWindow {
        id: u32,
        web_contents_id: u32,
        options: Value,
        #[serde(default)]
        preload: Option<String>,
    },
    LoadUrl {
        web_contents_id: u32,
        url: String,
    },
    WindowOp {
        id: u32,
        op: WindowOp,
    },
    SetFullScreen {
        id: u32,
        on: bool,
    },
    SetTitle {
        id: u32,
        title: String,
    },
    SetBounds {
        id: u32,
        bounds: Bounds,
    },
    SetMinimumSize {
        id: u32,
        width: i32,
        height: i32,
    },
    IpcSend {
        web_contents_id: u32,
        payload: String,
    },
    EditCommand {
        web_contents_id: u32,
        command: EditCommand,
    },
    NavigationReply {
        request_id: u32,
        allow: bool,
    },
    WindowOpenReply {
        request_id: u32,
        allow: bool,
    },
    ProtocolResponse {
        request_id: u32,
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    ShowDialog {
        request_id: u32,
        #[serde(default)]
        window_id: Option<u32>,
        kind: DialogKind,
        options: Value,
    },
    Quit {
        code: i32,
    },
}

/// UI thread to JS thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UiEvent {
    Ready {},
    /// Every page has been quiet for a while: the main runtime runs a shrinking GC.
    GcHint {},
    WindowState {
        id: u32,
        bounds: Bounds,
        maximized: bool,
        minimized: bool,
        full_screen: bool,
        focused: bool,
        visible: bool,
    },
    CloseRequested {
        id: u32,
    },
    Closed {
        id: u32,
    },
    DidStartLoading {
        web_contents_id: u32,
    },
    DomReady {
        web_contents_id: u32,
    },
    DidFinishLoad {
        web_contents_id: u32,
    },
    FirstFrame {
        web_contents_id: u32,
    },
    /// A page could not be loaded (Chromium's net error code and name).
    DidFailLoad {
        web_contents_id: u32,
        error_code: i32,
        error_description: String,
        url: String,
    },
    TitleChanged {
        web_contents_id: u32,
        title: String,
    },
    ConsoleMessage {
        web_contents_id: u32,
        level: String,
        message: String,
    },
    Ipc {
        web_contents_id: u32,
        payload: String,
    },
    Navigation {
        request_id: u32,
        web_contents_id: u32,
        url: String,
    },
    WindowOpen {
        request_id: u32,
        web_contents_id: u32,
        url: String,
        frame_name: String,
        features: String,
    },
    ProtocolRequest {
        request_id: u32,
        url: String,
        method: String,
        headers: Vec<(String, String)>,
    },
    RendererGone {
        web_contents_id: u32,
        reason: String,
        exit_code: i32,
    },
    BeforeInput {
        web_contents_id: u32,
        input: Value,
    },
    DialogResult {
        request_id: u32,
        canceled: bool,
        file_paths: Vec<String>,
        #[serde(default)]
        file_path: Option<String>,
    },
}

/// An op value as JSON. Whole-number floats become integers (what serde expects for `u32`);
/// `undefined` object members are left out; bytes become arrays of numbers.
pub fn op_to_json(value: &OpValue) -> Value {
    match value {
        OpValue::Undefined | OpValue::Null => Value::Null,
        OpValue::Bool(b) => Value::Bool(*b),
        OpValue::Number(n) => number(*n),
        OpValue::BigInt(n) => Value::from(*n),
        OpValue::String(s) => Value::String(s.clone()),
        OpValue::Bytes(bytes) => Value::Array(bytes.iter().map(|b| Value::from(*b)).collect()),
        OpValue::Array(items) => Value::Array(items.iter().map(op_to_json).collect()),
        OpValue::Object(fields) => Value::Object(
            fields
                .iter()
                .filter(|(_, v)| !matches!(v, OpValue::Undefined))
                .map(|(k, v)| (k.clone(), op_to_json(v)))
                .collect(),
        ),
    }
}

fn number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        Value::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
    }
}

/// JSON as an op value (numbers as doubles, as JS has them).
pub fn json_to_op(value: &Value) -> OpValue {
    match value {
        Value::Null => OpValue::Null,
        Value::Bool(b) => OpValue::Bool(*b),
        Value::Number(n) => OpValue::Number(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => OpValue::String(s.clone()),
        Value::Array(items) => OpValue::Array(items.iter().map(json_to_op).collect()),
        Value::Object(map) => OpValue::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), json_to_op(v)))
                .collect(),
        ),
    }
}

impl UiCommand {
    pub fn from_op_value(value: &OpValue) -> Result<UiCommand, OpError> {
        serde_json::from_value(op_to_json(value)).map_err(|e| {
            OpError::with_code("ERR_INVALID_ARG_VALUE", format!("bad UI command: {e}"))
        })
    }

    pub fn to_op_value(&self) -> OpValue {
        json_to_op(&serde_json::to_value(self).expect("a command serializes"))
    }
}

impl UiEvent {
    pub fn from_op_value(value: &OpValue) -> Result<UiEvent, OpError> {
        serde_json::from_value(op_to_json(value))
            .map_err(|e| OpError::with_code("ERR_INVALID_ARG_VALUE", format!("bad UI event: {e}")))
    }

    pub fn to_op_value(&self) -> OpValue {
        json_to_op(&serde_json::to_value(self).expect("an event serializes"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_round_trips_through_op_values() {
        let command = UiCommand::SetBounds {
            id: 2,
            bounds: Bounds {
                x: 1,
                y: -2,
                width: 800,
                height: 600,
            },
        };
        assert_eq!(
            UiCommand::from_op_value(&command.to_op_value()).unwrap(),
            command
        );
    }

    #[test]
    fn js_numbers_are_accepted_as_integers() {
        let value = OpValue::Object(vec![
            ("type".into(), OpValue::String("quit".into())),
            ("code".into(), OpValue::Number(3.0)),
        ]);
        assert_eq!(
            UiCommand::from_op_value(&value).unwrap(),
            UiCommand::Quit { code: 3 }
        );
    }

    #[test]
    fn event_uses_camel_case_fields() {
        let event = UiEvent::DidFinishLoad { web_contents_id: 4 };
        let OpValue::Object(fields) = event.to_op_value() else {
            panic!("an object")
        };
        assert!(fields.contains(&("type".into(), OpValue::String("didFinishLoad".into()))));
        assert!(fields.contains(&("webContentsId".into(), OpValue::Number(4.0))));
    }

    #[test]
    fn unknown_command_is_an_error() {
        let value = OpValue::Object(vec![("type".into(), OpValue::String("nope".into()))]);
        assert!(UiCommand::from_op_value(&value).is_err());
    }
}
