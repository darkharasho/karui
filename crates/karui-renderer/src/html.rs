//! Reading a page's scripts and title out of its HTML, for [`crate::RendererBoot`].

use std::path::Path;

use anyhow::Context;

/// A script that logs what Chromium's console does for a subresource that can't be read.
fn failed_script(src: &str, err: &std::io::Error) -> String {
    let code = match err.kind() {
        std::io::ErrorKind::NotFound => "ERR_FILE_NOT_FOUND",
        std::io::ErrorKind::PermissionDenied => "ERR_ACCESS_DENIED",
        _ => "ERR_FAILED",
    };
    let message = format!("Failed to load resource: net::{code} ({src})");
    format!("console.error({});", serde_json::Value::String(message))
}

/// Script sources in document order (a `src` script is read from `base_dir`, an inline script's
/// body is taken as is), plus the `<title>`. A `src` script that can't be read becomes one that
/// logs the error to the page's console, as Chromium does; the page still loads.
pub fn page_scripts_from_html(
    html: &str,
    base_dir: &Path,
) -> anyhow::Result<(Vec<String>, Option<String>)> {
    let mut scripts = Vec::new();
    let mut title = None;
    let lower = html.to_ascii_lowercase();
    let mut at = 0;
    while let Some(found) = lower[at..].find('<') {
        let start = at + found;
        let rest = &lower[start..];
        if rest.starts_with("<!--") {
            at = lower[start..].find("-->").map_or(html.len(), |end| start + end + 3);
        } else if is_tag(rest, "<script") {
            let tag_end = html[start..]
                .find('>')
                .map(|i| start + i)
                .context("unterminated <script> tag")?;
            let attrs = &html[start + "<script".len()..tag_end];
            let body_start = tag_end + 1;
            let close = lower[body_start..]
                .find("</script")
                .map(|i| body_start + i)
                .context("<script> without </script>")?;
            if is_javascript(attribute(attrs, "type").as_deref()) {
                match attribute(attrs, "src") {
                    Some(src) => {
                        let relative = src.split(['?', '#']).next().unwrap_or("");
                        let path = base_dir.join(relative.trim_start_matches("./").trim_start_matches('/'));
                        // As in Chromium, a script that can't be read doesn't fail the page:
                        // it is skipped and the page's console logs the error.
                        scripts.push(std::fs::read_to_string(&path).unwrap_or_else(|err| {
                            failed_script(&src, &err)
                        }));
                    }
                    None => scripts.push(html[body_start..close].to_owned()),
                }
            }
            at = lower[close..].find('>').map_or(html.len(), |end| close + end + 1);
        } else if is_tag(rest, "<title") && title.is_none() {
            let tag_end = html[start..].find('>').map(|i| start + i);
            if let Some(tag_end) = tag_end {
                let close = lower[tag_end..].find("</title").map_or(html.len(), |i| tag_end + i);
                title = Some(html[tag_end + 1..close].trim().to_owned());
                at = close;
            } else {
                at = start + 1;
            }
        } else {
            at = start + 1;
        }
    }
    Ok((scripts, title))
}

/// `rest` starts with the tag `name` (and not a longer name like `<scripts`).
fn is_tag(rest: &str, name: &str) -> bool {
    rest.starts_with(name)
        && rest[name.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_whitespace() || c == '>' || c == '/')
}

/// A script with no type, a module or a JavaScript MIME type runs; JSON, import maps and
/// templates do not.
fn is_javascript(kind: Option<&str>) -> bool {
    match kind.map(|k| k.trim().to_ascii_lowercase()) {
        None => true,
        Some(k) => k.is_empty() || k == "module" || k.contains("javascript"),
    }
}

/// The value of attribute `name` in a tag's attribute text.
fn attribute(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let start = from + found;
        from = start + name.len();
        let before_ok = start == 0 || lower.as_bytes()[start - 1].is_ascii_whitespace();
        let after = attrs[from..].trim_start();
        if !before_ok || !after.starts_with('=') {
            continue;
        }
        let value = after[1..].trim_start();
        return Some(match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or("").to_owned(),
            _ => value
                .split(|c: char| c.is_ascii_whitespace() || c == '>')
                .next()
                .unwrap_or("")
                .to_owned(),
        });
    }
    None
}
