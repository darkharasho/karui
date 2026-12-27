//! Host events (GPUI -> renderer): the JSON the page's dispatcher receives, and the small state
//! that decides which node gets a pointer event.
//!
//! GPUI delivers a mouse event to every element under the pointer; a browser delivers it to the
//! topmost one and lets it bubble. [`Pointer`] picks the topmost: the view resets it with a
//! capture-phase listener on the root, and the first node whose (bubble-phase) listener runs
//! claims the event.

use std::cell::Cell;

use gpui::{Keystroke, Modifiers, MouseButton, Pixels, Point};
use karui_tree::AppRegion;
use serde_json::{Value, json};

/// The DOM `button` of a mouse button.
pub fn button_code(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        // Back and forward.
        _ => 3,
    }
}

fn mods(m: &Modifiers) -> [(&'static str, Value); 4] {
    [
        ("ctrlKey", m.control.into()),
        ("shiftKey", m.shift.into()),
        ("altKey", m.alt.into()),
        ("metaKey", m.platform.into()),
    ]
}

fn with_mods(mut event: Value, m: &Modifiers) -> String {
    let map = event.as_object_mut().expect("an object");
    for (key, value) in mods(m) {
        map.insert(key.into(), value);
    }
    event.to_string()
}

/// `click`, `contextmenu`, `mousedown` or `mouseup` on node `target`.
pub fn mouse_json(kind: &str, target: u64, position: Point<Pixels>, button: MouseButton, m: &Modifiers) -> String {
    with_mods(mouse_value(kind, target, position, button), m)
}

fn mouse_value(kind: &str, target: u64, position: Point<Pixels>, button: MouseButton) -> Value {
    json!({
        "type": kind,
        "target": target,
        "clientX": f32::from(position.x),
        "clientY": f32::from(position.y),
        "button": button_code(button),
    })
}

/// `mousedown` on node `target`. `press` numbers a press whose focus change waits for the
/// page's answer (whether it prevented the default).
pub fn mouse_down_json(
    target: u64,
    position: Point<Pixels>,
    button: MouseButton,
    m: &Modifiers,
    press: Option<u64>,
) -> String {
    let mut event = mouse_value("mousedown", target, position, button);
    if let Some(press) = press {
        event.as_object_mut().expect("an object").insert("press".into(), press.into());
    }
    with_mods(event, m)
}

/// `mousemove` on node `target`.
pub fn move_json(target: u64, position: Point<Pixels>, m: &Modifiers) -> String {
    with_mods(mouse_value("mousemove", target, position, MouseButton::Left), m)
}

/// `mouseenter` or `mouseleave` of node `target`, at the pointer's `position`.
pub fn hover_json(kind: &str, target: u64, position: Point<Pixels>, m: &Modifiers) -> String {
    with_mods(mouse_value(kind, target, position, MouseButton::Left), m)
}

pub fn input_json(target: u64, value: &str) -> String {
    json!({"type": "input", "target": target, "value": value}).to_string()
}

/// `input` on text field `target`. `seq` numbers the event: the page's answer names it (see
/// `in_flight`).
pub fn field_input_json(target: u64, value: &str, seq: u64) -> String {
    json!({"type": "input", "target": target, "value": value, "seq": seq}).to_string()
}

/// `focus`, `blur`, `error` or `load` on node `target`.
pub fn node_json(kind: &str, target: u64) -> String {
    json!({"type": kind, "target": target}).to_string()
}

/// The DOM `key` and `code` of a GPUI keystroke.
pub fn dom_key(k: &Keystroke) -> (String, String) {
    let named = match k.key.as_str() {
        "enter" => Some(("Enter", "Enter")),
        "escape" => Some(("Escape", "Escape")),
        "backspace" => Some(("Backspace", "Backspace")),
        "delete" => Some(("Delete", "Delete")),
        "tab" => Some(("Tab", "Tab")),
        "space" => Some((" ", "Space")),
        "left" => Some(("ArrowLeft", "ArrowLeft")),
        "right" => Some(("ArrowRight", "ArrowRight")),
        "up" => Some(("ArrowUp", "ArrowUp")),
        "down" => Some(("ArrowDown", "ArrowDown")),
        "home" => Some(("Home", "Home")),
        "end" => Some(("End", "End")),
        "pageup" => Some(("PageUp", "PageUp")),
        "pagedown" => Some(("PageDown", "PageDown")),
        "insert" => Some(("Insert", "Insert")),
        _ => None,
    };
    if let Some((key, code)) = named {
        return (key.into(), code.into());
    }
    let base = k.key.as_str();
    let mut chars = base.chars();
    let (first, rest) = (chars.next(), chars.next());
    // The typed character wins for `key` (shifted letters, other layouts); `code` is the
    // physical key, approximated from the unshifted one.
    let key = match (&k.key_char, base) {
        (Some(c), _) if !c.is_empty() => c.clone(),
        (_, b) if b.len() > 1 && b.starts_with('f') && b[1..].chars().all(|c| c.is_ascii_digit()) => b.to_uppercase(),
        (_, b) if b.chars().count() == 1 && k.modifiers.shift => b.to_uppercase(),
        (_, b) => b.to_owned(),
    };
    let code = match (first, rest) {
        (Some(c), None) if c.is_ascii_alphabetic() => format!("Key{}", c.to_ascii_uppercase()),
        (Some(c), None) if c.is_ascii_digit() => format!("Digit{c}"),
        (Some('/'), None) => "Slash".into(),
        (Some('.'), None) => "Period".into(),
        (Some(','), None) => "Comma".into(),
        (Some(';'), None) => "Semicolon".into(),
        (Some('\''), None) => "Quote".into(),
        (Some('-'), None) => "Minus".into(),
        (Some('='), None) => "Equal".into(),
        (Some('['), None) => "BracketLeft".into(),
        (Some(']'), None) => "BracketRight".into(),
        (Some('\\'), None) => "Backslash".into(),
        (Some('`'), None) => "Backquote".into(),
        _ if base.starts_with('f') && base[1..].chars().all(|c| c.is_ascii_digit()) && base.len() > 1 => base.to_uppercase(),
        _ => base.to_owned(),
    };
    (key, code)
}

/// `keydown` for the focused node (`None`: no focus, a window-level event).
pub fn key_json(target: Option<u64>, k: &Keystroke) -> String {
    key_event_json("keydown", target, k)
}

/// `keydown` or `keyup` for the focused node.
pub fn key_event_json(kind: &str, target: Option<u64>, k: &Keystroke) -> String {
    let (key, code) = dom_key(k);
    with_mods(json!({"type": kind, "target": target, "key": key, "code": code}), &k.modifiers)
}

/// Whether a keystroke is no key press: a lone modifier's release (GPUI reports it as one) or
/// an input method's empty marker.
pub fn is_modifier_key(k: &Keystroke) -> bool {
    k.key.is_empty() || matches!(k.key.as_str(), "shift" | "control" | "alt" | "platform" | "function")
}

/// Which node a pointer event belongs to (see the module docs).
#[derive(Default)]
pub struct Pointer {
    claimed: Cell<bool>,
    region: Cell<Option<AppRegion>>,
    target: Cell<Option<u64>>,
}

impl Pointer {
    /// A new event starts: nobody has it yet.
    pub fn reset(&self) {
        self.claimed.set(false);
        self.region.set(None);
        self.target.set(None);
    }

    /// The first caller after `reset` gets true; `region` is the claiming node's app region and
    /// `id` the node.
    pub fn claim(&self, region: Option<AppRegion>, id: u64) -> bool {
        if self.claimed.replace(true) {
            return false;
        }
        self.region.set(region);
        self.target.set(Some(id));
        true
    }

    /// The node that claimed the event.
    pub fn target(&self) -> Option<u64> {
        self.target.get()
    }

    /// The app region of the node that claimed the event.
    pub fn region(&self) -> Option<AppRegion> {
        self.region.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(key: &str, key_char: Option<&str>, shift: bool) -> Keystroke {
        Keystroke {
            modifiers: Modifiers { shift, ..Default::default() },
            key: key.into(),
            key_char: key_char.map(Into::into),
        }
    }

    #[test]
    fn keys_map_to_dom_names() {
        assert_eq!(dom_key(&stroke("enter", None, false)), ("Enter".into(), "Enter".into()));
        assert_eq!(dom_key(&stroke("left", None, false)).0, "ArrowLeft");
        assert_eq!(dom_key(&stroke("l", Some("l"), false)), ("l".into(), "KeyL".into()));
        assert_eq!(dom_key(&stroke("l", Some("L"), true)), ("L".into(), "KeyL".into()));
        assert_eq!(dom_key(&stroke("/", Some("/"), false)), ("/".into(), "Slash".into()));
        assert_eq!(dom_key(&stroke("f5", None, false)), ("F5".into(), "F5".into()));
        assert_eq!(dom_key(&stroke("space", Some(" "), false)), (" ".into(), "Space".into()));
    }

    #[test]
    fn the_first_claim_wins() {
        let p = Pointer::default();
        assert!(p.claim(Some(AppRegion::NoDrag), 7));
        assert!(!p.claim(Some(AppRegion::Drag), 8));
        assert_eq!(p.region(), Some(AppRegion::NoDrag));
        assert_eq!(p.target(), Some(7));
        p.reset();
        assert!(p.claim(None, 9));
        assert_eq!(p.region(), None);
        assert_eq!(p.target(), Some(9));
    }
}
