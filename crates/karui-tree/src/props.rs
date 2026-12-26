//! Element props: the typed subset the spike renders. Unknown keys are ignored.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Map, Value};

use crate::Decl;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EventMask(u32);

impl EventMask {
    pub const CLICK: EventMask = EventMask(1 << 0);
    pub const CONTEXT_MENU: EventMask = EventMask(1 << 1);
    pub const MOUSE_DOWN: EventMask = EventMask(1 << 2);
    pub const MOUSE_UP: EventMask = EventMask(1 << 3);
    pub const MOUSE_ENTER: EventMask = EventMask(1 << 4);
    pub const MOUSE_LEAVE: EventMask = EventMask(1 << 5);
    pub const CHANGE: EventMask = EventMask(1 << 6);
    pub const KEY_DOWN: EventMask = EventMask(1 << 7);
    pub const ERROR: EventMask = EventMask(1 << 8);
    pub const LOAD: EventMask = EventMask(1 << 9);
    pub const FOCUS: EventMask = EventMask(1 << 10);
    pub const BLUR: EventMask = EventMask(1 << 11);
    pub const MOUSE_MOVE: EventMask = EventMask(1 << 12);
    pub const KEY_UP: EventMask = EventMask(1 << 13);
    pub const SCROLL: EventMask = EventMask(1 << 14);
    pub const WHEEL: EventMask = EventMask(1 << 15);
    pub const SUBMIT: EventMask = EventMask(1 << 16);
    pub const TOGGLE: EventMask = EventMask(1 << 17);
    /// `onDragEnter`.
    pub const DRAG_ENTER: EventMask = EventMask(1 << 18);
    /// `onInput` (`onChange` is [`EventMask::CHANGE`]).
    pub const INPUT: EventMask = EventMask(1 << 19);
    /// `onLinkClick` on a `karui-markdown`: a link in it was clicked.
    pub const LINK_CLICK: EventMask = EventMask(1 << 20);
    /// `onDragOver`.
    pub const DRAG_OVER: EventMask = EventMask(1 << 21);
    /// `onDragLeave`.
    pub const DRAG_LEAVE: EventMask = EventMask(1 << 22);
    /// `onDrop`.
    pub const DROP: EventMask = EventMask(1 << 23);
    /// Any of the four OS file drag events.
    pub const DRAG: EventMask = EventMask((1 << 18) | (1 << 21) | (1 << 22) | (1 << 23));

    /// The raw bits.
    pub fn bits(self) -> u32 {
        self.0
    }

    pub fn from_bits(bits: u32) -> EventMask {
        EventMask(bits)
    }

    pub fn contains(self, other: EventMask) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether `self` and `other` have a bit in common.
    pub fn intersects(self, other: EventMask) -> bool {
        self.0 & other.0 != 0
    }

    /// The bits both have.
    pub fn intersection(self, other: EventMask) -> EventMask {
        EventMask(self.0 & other.0)
    }

    /// The bits either has.
    pub fn union(self, other: EventMask) -> EventMask {
        EventMask(self.0 | other.0)
    }

    pub fn insert(&mut self, other: EventMask) {
        self.0 |= other.0;
    }

    pub fn remove(&mut self, other: EventMask) {
        self.0 &= !other.0;
    }

    /// The mask bit of event type `kind` (`"mousedown"`, `"keyup"`...) as the page-wide listener
    /// op names it; `None` for a type the host has no event for. `mouseenter` and `mouseleave`
    /// are absent: they do not bubble, so `document` never sees them.
    pub fn for_event(kind: &str) -> Option<EventMask> {
        Some(match kind {
            "click" => Self::CLICK,
            "contextmenu" => Self::CONTEXT_MENU,
            "mousedown" => Self::MOUSE_DOWN,
            "mouseup" => Self::MOUSE_UP,
            "mousemove" => Self::MOUSE_MOVE,
            "keydown" => Self::KEY_DOWN,
            "keyup" => Self::KEY_UP,
            "change" => Self::CHANGE,
            "input" => Self::INPUT,
            "error" => Self::ERROR,
            "load" => Self::LOAD,
            "focus" | "focusin" => Self::FOCUS,
            "blur" | "focusout" => Self::BLUR,
            "scroll" => Self::SCROLL,
            "wheel" => Self::WHEEL,
            "submit" => Self::SUBMIT,
            "toggle" => Self::TOGGLE,
            "dragenter" => Self::DRAG_ENTER,
            "dragover" => Self::DRAG_OVER,
            "dragleave" => Self::DRAG_LEAVE,
            "drop" => Self::DROP,
            "linkclick" => Self::LINK_CLICK,
            _ => return None,
        })
    }

    fn for_prop(key: &str) -> Option<EventMask> {
        Some(match key {
            "onClick" => Self::CLICK,
            "onContextMenu" => Self::CONTEXT_MENU,
            "onMouseDown" => Self::MOUSE_DOWN,
            "onMouseUp" => Self::MOUSE_UP,
            "onMouseEnter" => Self::MOUSE_ENTER,
            "onMouseLeave" => Self::MOUSE_LEAVE,
            "onChange" => Self::CHANGE,
            "onKeyDown" => Self::KEY_DOWN,
            "onError" => Self::ERROR,
            "onLoad" => Self::LOAD,
            "onFocus" => Self::FOCUS,
            "onBlur" => Self::BLUR,
            "onMouseMove" => Self::MOUSE_MOVE,
            "onKeyUp" => Self::KEY_UP,
            "onScroll" => Self::SCROLL,
            "onWheel" => Self::WHEEL,
            "onSubmit" => Self::SUBMIT,
            "onToggle" => Self::TOGGLE,
            "onDragEnter" => Self::DRAG_ENTER,
            "onDragOver" => Self::DRAG_OVER,
            "onDragLeave" => Self::DRAG_LEAVE,
            "onDrop" => Self::DROP,
            "onInput" => Self::INPUT,
            "onLinkClick" => Self::LINK_CLICK,
            _ => return None,
        })
    }
}

const SVG_KEYS: [&str; 17] = [
    "viewBox", "d", "fill", "fillRule", "stroke", "strokeWidth", "strokeLinejoin", "strokeLinecap",
    "strokeOpacity", "rx", "width", "height", "cx", "cy", "r", "x", "y",
];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Props {
    pub class_name: Option<Arc<str>>,
    pub style: Option<Decl>,
    pub src: Option<String>,
    pub value: Option<String>,
    pub placeholder: Option<String>,
    pub input_type: Option<String>,
    pub disabled: bool,
    /// A text field's `readOnly`.
    pub read_only: bool,
    /// An input's `checked` (for `peer-checked:` and `has-[:checked]:`).
    pub checked: bool,
    /// A `<details>`'s `open` (for `[&[open]]:` and `[[open]>&]:`).
    pub open: bool,
    pub auto_focus: bool,
    /// `tabIndex`: the node's place in the Tab order (negative: none).
    pub tab_index: Option<i32>,
    /// An `<a>`'s `href`.
    pub href: Option<String>,
    /// A form control's `name`.
    pub name: Option<String>,
    /// The element's `id` (what a label's `htmlFor` names).
    pub id: Option<String>,
    /// A `<label>`'s `htmlFor`: the id of the control it is for.
    pub html_for: Option<String>,
    /// A number or range input's `min`, `max` and `step`, as written (`step` may be `"any"`).
    pub min: Option<String>,
    pub max: Option<String>,
    pub step: Option<String>,
    /// A `<textarea>`'s `rows`.
    pub rows: Option<u32>,
    /// `inert` (a React 19 boolean): the subtree takes no pointer or keyboard input and has no focus.
    pub inert: bool,
    pub title: Option<String>,
    /// A `karui-markdown`'s `source`: its Markdown text.
    pub source: Option<Arc<str>>,
    /// A `karui-markdown`'s `base`: the URL its relative images (and links) resolve against.
    pub base: Option<Arc<str>>,
    /// A `karui-markdown`'s `linkBase`: the URL its relative links resolve against, if not `base`.
    pub link_base: Option<Arc<str>>,
    pub lazy: bool,
    pub events: EventMask,
    pub svg: BTreeMap<String, String>,
    /// The `__hidden` pseudo-prop (React Suspense hiding): the view skips hidden nodes.
    pub hidden: bool,
    /// `data-bench`: a no-op attribute the bench's scripted scroll and typing find nodes by (the
    /// only `data-*` attribute kept).
    pub bench: Option<String>,
}

/// The `Decl` keys that hold a length.
const LEN_KEYS: [&str; 23] = [
    "top", "right", "bottom", "left", "columnGap", "rowGap", "width", "height", "minWidth", "minHeight",
    "maxWidth", "maxHeight", "marginTop", "marginRight", "marginBottom", "marginLeft", "paddingTop",
    "paddingRight", "paddingBottom", "paddingLeft", "lineHeight", "leading", "flexBasis",
];

/// A React `lineHeight`: a number (or a unitless string) is a multiple of the font size, as in
/// React DOM; anything else is a length.
fn line_height_of(v: &Value) -> Option<Value> {
    let factor = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    match factor {
        Some(f) => Some(serde_json::json!({ "pct": f * 100.0 })),
        None => len_of(v),
    }
}

/// A React `style` value as a length: `12` and `"12px"` are px (as in React DOM), `"50%"` is a
/// percentage, `"2rem"` is 16 px a rem, `"auto"` is auto. Anything else is left for `Decl` to
/// reject.
fn len_of(v: &Value) -> Option<Value> {
    use serde_json::json;
    let text = match v {
        Value::Number(n) => return Some(json!({ "px": n })),
        Value::String(s) => s.trim(),
        _ => return None,
    };
    if text == "auto" {
        return Some(json!("auto"));
    }
    let number = |t: &str| t.trim().parse::<f64>().ok();
    if let Some(p) = text.strip_suffix('%') {
        return Some(json!({ "pct": number(p)? }));
    }
    if let Some(r) = text.strip_suffix("rem") {
        return Some(json!({ "px": number(r)? * 16.0 }));
    }
    Some(json!({ "px": number(text.strip_suffix("px").unwrap_or(text))? }))
}

/// Turns a React-form `style` object (what a component writes: numbers for px, `visibility`)
/// into the `Decl` JSON form. Values already in `Decl` form pass through unchanged.
fn react_style(v: &Value) -> Value {
    let Value::Object(map) = v else { return v.clone() };
    let mut out = Map::new();
    for (key, value) in map {
        if key == "visibility" {
            out.insert("visibilityHidden".into(), Value::Bool(value.as_str() == Some("hidden")));
        } else if key == "lineHeight"
            && let Some(len) = line_height_of(value)
        {
            out.insert(key.clone(), len);
        } else if LEN_KEYS.contains(&key.as_str())
            && let Some(len) = len_of(value)
        {
            out.insert(key.clone(), len);
        } else {
            out.insert(key.clone(), value.clone());
        }
    }
    Value::Object(out)
}

pub(crate) fn text_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn is_svg_key(k: &str) -> bool {
    SVG_KEYS.contains(&k)
}

impl Props {
    /// Applies a props diff, ignoring a malformed `style` (use `try_merge` to see it as an error).
    pub fn merge(&mut self, set: &Map<String, Value>, unset: &[String]) {
        let _ = self.try_merge(set, unset);
    }

    /// Like `merge`, but a `style` that is not a valid `Decl` is an error. On error `self` may be
    /// partially updated; callers needing atomicity merge into a copy.
    pub fn try_merge(&mut self, set: &Map<String, Value>, unset: &[String]) -> Result<(), String> {
        for k in unset {
            self.unset_key(k);
        }
        for (k, v) in set {
            self.set_key(k, v)?;
        }
        Ok(())
    }

    /// Clears `ev` for a handler that went away.
    fn clear_event(&mut self, ev: EventMask) {
        self.events.remove(ev);
    }

    fn unset_key(&mut self, k: &str) {
        match k {
            "className" => self.class_name = None,
            "style" => self.style = None,
            "src" => self.src = None,
            "value" => self.value = None,
            "placeholder" => self.placeholder = None,
            "type" => self.input_type = None,
            "disabled" => self.disabled = false,
            "readOnly" => self.read_only = false,
            "checked" => self.checked = false,
            "open" => self.open = false,
            "autoFocus" => self.auto_focus = false,
            "tabIndex" => self.tab_index = None,
            "href" => self.href = None,
            "name" => self.name = None,
            "id" => self.id = None,
            "htmlFor" => self.html_for = None,
            "min" => self.min = None,
            "max" => self.max = None,
            "step" => self.step = None,
            "rows" => self.rows = None,
            "inert" => self.inert = false,
            "title" => self.title = None,
            "source" => self.source = None,
            "base" => self.base = None,
            "linkBase" => self.link_base = None,
            "loading" => self.lazy = false,
            "__hidden" => self.hidden = false,
            "data-bench" => self.bench = None,
            _ => {
                if let Some(ev) = EventMask::for_prop(k) {
                    self.clear_event(ev);
                } else if is_svg_key(k) {
                    self.svg.remove(k);
                }
            }
        }
    }

    fn set_key(&mut self, k: &str, v: &Value) -> Result<(), String> {
        let truthy = |v: &Value| v.as_bool().unwrap_or(false);
        match k {
            "className" => self.class_name = v.as_str().map(Arc::from),
            // `style` replaces the whole inline style; it is never merged.
            "style" => {
                self.style = match v {
                    Value::Null => None,
                    _ => Some(
                        serde_json::from_value(react_style(v))
                            .map_err(|e| format!("bad style: {e}"))?,
                    ),
                }
            }
            "src" => self.src = text_of(v),
            "value" => self.value = text_of(v),
            "placeholder" => self.placeholder = text_of(v),
            "type" => self.input_type = text_of(v),
            "disabled" => self.disabled = truthy(v),
            "readOnly" => self.read_only = truthy(v),
            "checked" => self.checked = truthy(v),
            "open" => self.open = truthy(v),
            "autoFocus" => self.auto_focus = truthy(v),
            "tabIndex" => self.tab_index = text_of(v).and_then(|i| i.trim().parse().ok()),
            "href" => self.href = text_of(v),
            "name" => self.name = text_of(v),
            "id" => self.id = text_of(v),
            "htmlFor" => self.html_for = text_of(v),
            "min" => self.min = text_of(v),
            "max" => self.max = text_of(v),
            "step" => self.step = text_of(v),
            "rows" => self.rows = text_of(v).and_then(|rows| rows.trim().parse().ok()).filter(|rows| *rows > 0),
            // React 19 renders `inert=""` for true; accept the empty string and "true" too.
            "inert" => self.inert = truthy(v) || matches!(v.as_str(), Some("" | "true")),
            "title" => self.title = text_of(v),
            "source" => self.source = text_of(v).map(Arc::from),
            "base" => self.base = text_of(v).map(Arc::from),
            "linkBase" => self.link_base = text_of(v).map(Arc::from),
            "loading" => self.lazy = v.as_str() == Some("lazy"),
            "__hidden" => self.hidden = truthy(v),
            "data-bench" => self.bench = text_of(v),
            _ => {
                if let Some(ev) = EventMask::for_prop(k) {
                    if truthy(v) { self.events.insert(ev) } else { self.clear_event(ev) }
                } else if is_svg_key(k) {
                    match text_of(v) {
                        Some(s) => {
                            self.svg.insert(k.to_owned(), s);
                        }
                        None => {
                            self.svg.remove(k);
                        }
                    }
                }
                // Anything else (including `__` pseudo-props) is ignored.
            }
        }
        Ok(())
    }
}
