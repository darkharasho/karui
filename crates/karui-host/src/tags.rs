//! What the HTML tags add to a node besides what its classes say: the browser's own defaults of
//! `pre` and `code`, which elements are form controls (a disabled `fieldset` disables the ones
//! inside it), `inert` subtrees, and where an `<img src>` points.

use std::path::{Component, Path};
use std::sync::OnceLock;

use karui_tree::{Decl, Node, NodeKind, Tag, Tree, WhiteSpace};

/// Families tried for `monospace`, first installed wins (GPUI has no generic family names).
pub(crate) const MONOSPACE: [&str; 9] = [
    "ui-monospace", "SFMono-Regular", "Menlo", "Consolas", "DejaVu Sans Mono", "Liberation Mono",
    "Noto Sans Mono", "Cascadia Mono", "Courier New",
];

/// The style the browser gives `tag` before any class: `pre` keeps its white space in the
/// monospace font, `code` is monospace. Classes and inline styles override it.
pub(crate) fn defaults(tag: &Tag) -> Option<&'static Decl> {
    static CODE: OnceLock<Decl> = OnceLock::new();
    static PRE: OnceLock<Decl> = OnceLock::new();
    let code = || Decl { font_family: Some(MONOSPACE.iter().map(|f| (*f).to_owned()).collect()), ..Default::default() };
    match tag {
        Tag::Code => Some(CODE.get_or_init(code)),
        Tag::Pre => Some(PRE.get_or_init(|| Decl { white_space: Some(WhiteSpace::Pre), ..code() })),
        _ => None,
    }
}

/// The elements a disabled `fieldset` disables (and `:disabled` matches).
pub(crate) fn is_control(tag: &Tag) -> bool {
    matches!(tag, Tag::Button | Tag::Input | Tag::Textarea | Tag::Select | Tag::Fieldset)
}

/// Whether node `id` takes no input: it is disabled (itself, or as a control in a disabled
/// `fieldset`), or it is in an `inert` subtree. Such a node cannot be focused.
pub(crate) fn blocked(tree: &Tree, id: u64) -> bool {
    let Some(Node { kind: NodeKind::Element { tag, props }, .. }) = tree.node(id) else { return false };
    if props.disabled || props.inert {
        return true;
    }
    let control = is_control(tag);
    let mut at = tree.parent(id);
    while let Some(parent) = at {
        if let Some(Node { kind: NodeKind::Element { tag, props }, .. }) = tree.node(parent) {
            if props.inert || (control && *tag == Tag::Fieldset && props.disabled) {
                return true;
            }
        }
        at = tree.parent(parent);
    }
    false
}

/// What `loader.request` fails with, as a URL: the image path was refused (it climbs out of the
/// app folder, or has no folder to start from).
pub(crate) const REFUSED: &str = "karui-refused:";

/// Where an `<img src>` loads from. `data:`, `http(s):`, `file:` and the app's registered
/// schemes go as they are; a path without a scheme and an `app:` URL are paths in the page's
/// folder `dir`, returned as a `file:` URL. A path that leaves the folder (`..`) is refused:
/// the result is a [`REFUSED`] URL that fails with the reason.
pub(crate) fn resolve_image_src(src: &str, dir: Option<&Path>, schemes: &[String]) -> String {
    let scheme = src
        .split_once(':')
        .map(|(s, _)| s)
        .filter(|s| s.len() > 1 && s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)));
    let relative = match scheme {
        None => src,
        Some(s) if s.eq_ignore_ascii_case("app") && !schemes.iter().any(|r| r.eq_ignore_ascii_case(s)) => &src[s.len() + 1..],
        Some(_) => return src.to_owned(),
    };
    let refuse = |why: &str| format!("{REFUSED}{why}: {src}");
    let Some(dir) = dir else { return refuse("the page has no folder to resolve the path in") };
    let path = relative.split(['?', '#']).next().unwrap_or("");
    let decoded = percent_decode(path.trim_start_matches('/'));
    let mut out = dir.to_path_buf();
    for part in Path::new(&decoded).components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::CurDir => {}
            _ => return refuse("the path leaves the app folder"),
        }
    }
    if decoded.contains('\0') {
        return refuse("the path is not valid");
    }
    file_url(&out)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = ((bytes[i + 1] as char).to_digit(16), (bytes[i + 2] as char).to_digit(16))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The `file:` URL of `path` (what `commands::file_url_path` reads back).
fn file_url(path: &Path) -> String {
    let mut text = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        text = text.replace('\\', "/");
    }
    if !text.starts_with('/') {
        text.insert(0, '/');
    }
    let mut url = String::from("file://");
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/:".contains(&b) {
            url.push(b as char);
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_resolve_in_the_folder_and_cannot_leave_it() {
        let dir = std::path::PathBuf::from("/srv/app");
        let url = |s: &str| resolve_image_src(s, Some(&dir), &[]);
        assert_eq!(url("a/b.png"), "file:///srv/app/a/b.png");
        assert_eq!(url("./a b.png"), "file:///srv/app/a%20b.png");
        assert_eq!(url("app://a/b.png"), "file:///srv/app/a/b.png");
        assert_eq!(url("app:///a/b.png?x#y"), "file:///srv/app/a/b.png");
        assert_eq!(url("/a/b.png"), "file:///srv/app/a/b.png");
        for bad in ["../x.png", "a/../../x.png", "app://../x.png", "a/%2e%2e/%2e%2e/x.png"] {
            assert!(url(bad).starts_with(REFUSED), "{bad}: {}", url(bad));
        }
        assert_eq!(url("https://x/y.png"), "https://x/y.png");
        assert_eq!(url("data:image/png;base64,AA"), "data:image/png;base64,AA");
        assert_eq!(url("file:///etc/x.png"), "file:///etc/x.png");
        assert!(resolve_image_src("a.png", None, &[]).starts_with(REFUSED));
        // The app's own registered `app` scheme is the app's, not a path.
        assert_eq!(resolve_image_src("app://x/1", Some(&dir), &["app".into()]), "app://x/1");
    }
}
