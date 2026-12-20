//! Inline `<svg>`: the markup rebuilt from the tree's `svg`/`path`/`rect`/`circle` props.
//!
//! GPUI draws an SVG as an alpha mask tinted with the text colour, so an icon that only uses
//! `currentColor` and `none` is drawn that way ("monochrome"). Anything with its own colours
//! (a logo) is rasterised as an image instead.

use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

use karui_tree::{NodeKind, Tag, Tree};

/// The SVG attribute a React prop name stands for.
fn attribute(prop: &str) -> String {
    match prop {
        "viewBox" => "viewBox".to_owned(),
        _ => {
            let mut out = String::with_capacity(prop.len() + 2);
            for c in prop.chars() {
                if c.is_ascii_uppercase() {
                    out.push('-');
                    out.push(c.to_ascii_lowercase());
                } else {
                    out.push(c);
                }
            }
            out
        }
    }
}

fn escape(value: &str, out: &mut String) {
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

fn paints_with_text_color(value: &str) -> bool {
    value.eq_ignore_ascii_case("currentColor") || value.eq_ignore_ascii_case("none")
}

/// The `svg` element `svg_id` and its `path`/`rect`/`circle` children as SVG markup, and whether
/// it is monochrome: every `fill` and `stroke` is `currentColor` or `none`.
pub fn svg_markup(tree: &Tree, svg_id: u64) -> (String, bool) {
    build(tree, svg_id, None)
}

/// [`svg_markup`] sized to `size` pixels (its `width` and `height`), for rasterising an SVG at the
/// size it is drawn instead of its intrinsic size.
pub fn svg_markup_sized(tree: &Tree, svg_id: u64, size: (u32, u32)) -> String {
    build(tree, svg_id, Some(size)).0
}

fn build(tree: &Tree, svg_id: u64, size: Option<(u32, u32)>) -> (String, bool) {
    let mut out = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg""#);
    let mut monochrome = true;
    let mut write = |tag: &str, id: u64, out: &mut String, root: bool| {
        let Some(node) = tree.node(id) else { return };
        let NodeKind::Element { props, .. } = &node.kind else {
            return;
        };
        let has_view_box = props.svg.contains_key("viewBox");
        if !root {
            let _ = write!(out, "<{tag}");
        }
        for (name, value) in &props.svg {
            // A root with a viewBox is sized by its box, not by width and height attributes.
            if root && (has_view_box || size.is_some()) && matches!(name.as_str(), "width" | "height") {
                continue;
            }
            if matches!(name.as_str(), "fill" | "stroke") && !paints_with_text_color(value) {
                monochrome = false;
            }
            let _ = write!(out, " {}=\"", attribute(name));
            escape(value, out);
            out.push('"');
        }
    };
    write("svg", svg_id, &mut out, true);
    if let Some((w, h)) = size {
        if !tree.node(svg_id).is_some_and(|n| matches!(&n.kind, NodeKind::Element { props, .. } if props.svg.contains_key("viewBox")))
            && let Some((iw, ih)) = intrinsic_size(tree, svg_id)
        {
            let _ = write!(out, r#" viewBox="0 0 {iw} {ih}""#);
        }
        let _ = write!(out, r#" width="{w}" height="{h}""#);
    }
    out.push('>');
    for &child in tree.children(svg_id) {
        let tag = match tree.node(child).map(|n| &n.kind) {
            Some(NodeKind::Element { tag: Tag::Path, .. }) => "path",
            Some(NodeKind::Element { tag: Tag::Rect, .. }) => "rect",
            Some(NodeKind::Element {
                tag: Tag::Circle, ..
            }) => "circle",
            _ => continue,
        };
        write(tag, child, &mut out, false);
        out.push_str("/>");
    }
    out.push_str("</svg>");
    (out, monochrome)
}

/// A hash of what `svg_markup` reads, so a cached markup is rebuilt only when it changed.
pub fn svg_fingerprint(tree: &Tree, svg_id: u64) -> u64 {
    let mut hasher = DefaultHasher::new();
    let hash_node = |id: u64, hasher: &mut DefaultHasher| {
        id.hash(hasher);
        if let Some(Some(props)) = tree.node(id).map(|n| match &n.kind {
            NodeKind::Element { props, .. } => Some(props),
            NodeKind::Text(_) => None,
        }) {
            props.svg.hash(hasher);
        }
    };
    hash_node(svg_id, &mut hasher);
    for &child in tree.children(svg_id) {
        hash_node(child, &mut hasher);
    }
    hasher.finish()
}

/// The size an SVG without CSS size has: its `width`/`height`, else its `viewBox`'s.
pub fn intrinsic_size(tree: &Tree, svg_id: u64) -> Option<(f32, f32)> {
    let Some(NodeKind::Element { props, .. }) = tree.node(svg_id).map(|n| &n.kind) else {
        return None;
    };
    let number = |key: &str| {
        props
            .svg
            .get(key)
            .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
    };
    if let (Some(w), Some(h)) = (number("width"), number("height")) {
        return Some((w, h));
    }
    let mut parts = props
        .svg
        .get("viewBox")?
        .split([' ', ','])
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<f32>());
    let (_, _, w, h) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    Some((w, h))
}
