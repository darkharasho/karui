//! Whether a program is signed by who the installed app expects: electron-updater 6.8.9's
//! `verifySignature`, with builder-util-runtime's `parseDn`. The names are a real person's or
//! company's, and must not get into any message.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashMap;

/// Text as JavaScript has it, where an escape can also make half a character.
type Units = Vec<u16>;

/// Whether `subject`, a certificate's, is one of `expected`: each a plain name, which is the
/// certificate's `CN`, or a list of parts (`CN=…, O=…`), which it must all have.
pub(crate) fn is_expected(subject: &str, expected: &[String]) -> bool {
    let subject = parse(subject);
    expected.iter().any(|name| {
        let parts = parse(name);
        if parts.is_empty() {
            return subject.get(&units("CN")) == Some(&units(name));
        }
        parts.iter().all(|(key, value)| subject.get(key) == Some(value))
    })
}

fn units(text: &str) -> Units {
    text.encode_utf16().collect()
}

/// The parts of a distinguished name; none if `name` isn't one. It follows `parseDn` step by step, as
/// odd names must give the same here.
fn parse(name: &str) -> HashMap<Units, Units> {
    let name = units(name.trim_matches(is_js_space));
    let is = |i: usize, c: char| name.get(i).is_some_and(|&unit| u32::from(unit) == u32::from(c));
    let is_any = |i: usize, chars: &str| chars.chars().any(|c| is(i, c));
    let mut parts = HashMap::new();
    let mut key: Option<Units> = None;
    let mut token = Units::new();
    let mut quoted = false;
    let mut i = 0;
    while i < name.len() {
        if is(i, '"') {
            quoted = !quoted;
            i += 1;
            continue;
        }
        if !quoted {
            if is(i, '\\') {
                let two = &name[i + 1..name.len().min(i + 3)];
                match parse_hex(two) {
                    Some(unit) => {
                        token.push(unit);
                        i += 3;
                    }
                    None => {
                        token.extend(two.first());
                        i += 2;
                    }
                }
                // Cut short by the end, which `parseDn` then steps over.
                if i > name.len() {
                    return parts;
                }
                continue;
            }
            if key.is_none() && is(i, '=') {
                key = Some(std::mem::take(&mut token));
                i += 1;
                continue;
            }
            if is_any(i, ",;+") {
                let value = std::mem::take(&mut token);
                if let Some(key) = key.take() {
                    parts.insert(key, value);
                }
                i += 1;
                continue;
            }
            if is(i, ' ') {
                let next = (i..name.len()).find(|&next| !is(next, ' ')).unwrap_or(name.len());
                let ends = if key.is_none() { ",;=" } else { ",;+" };
                if token.is_empty() || next == name.len() || is_any(next, ends) {
                    i = next;
                    continue;
                }
            }
        }
        token.push(name[i]);
        i += 1;
    }
    if let Some(key) = key {
        parts.insert(key, token);
    }
    parts
}

/// `String.fromCharCode(parseInt(text, 16))`, or `None` where that is no number.
fn parse_hex(text: &[u16]) -> Option<u16> {
    let text = String::from_utf16_lossy(text);
    let text = text.trim_start_matches(is_js_space);
    let (is_negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    // Of two characters nothing is left after this.
    if digits.starts_with("0x") || digits.starts_with("0X") {
        return None;
    }
    let end = digits.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(digits.len());
    let value = u16::from_str_radix(&digits[..end], 16).ok()?;
    Some(if is_negative { value.wrapping_neg() } else { value })
}

/// What JavaScript's `trim` removes.
fn is_js_space(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signer_is_expected_by_its_common_name_or_by_every_part_given() {
        let subject = r#"CN="Example, Inc.", O=Example, C=US"#;
        assert!(is_expected(subject, &["Example, Inc.".into()]));
        assert!(is_expected(subject, &["C=US, O=Example".into()]));
        assert!(is_expected(subject, &["Other".into(), "Example, Inc.".into()]));
        for other in ["Example", "example, inc.", " Example, Inc.", "O=Other", "CN=Example", "C=US, O=Other", "C=US, L=Town", "cn=Example", ""] {
            assert!(!is_expected(subject, &[other.into()]), "{other}");
        }
        assert!(!is_expected(subject, &[]));
        // Without a common name there is nothing to compare a plain name with.
        assert!(!is_expected("O=Example", &["Example".into(), String::new()]));
        assert!(!is_expected("", &["Example".into(), String::new()]));
    }

    /// What builder-util-runtime's `parseDn` gives for each.
    #[test]
    fn names_are_read_as_electron_updater_reads_them() {
        let cases: &[(&str, &[(&str, &str)])] = &[
            (r#"CN="Example, Inc.", O=Example, C=US"#, &[("CN", "Example, Inc."), ("O", "Example"), ("C", "US")]),
            ("Example, Inc.", &[]),
            ("", &[]),
            ("   ", &[]),
            ("CN", &[]),
            ("=x", &[("", "x")]),
            ("CN=", &[("CN", "")]),
            ("CN=a=b", &[("CN", "a=b")]),
            ("cn=a", &[("cn", "a")]),
            // Separators, and a part without a value.
            ("CN=a;O=b + OU=c", &[("CN", "a"), ("O", "b"), ("OU", "c")]),
            ("CN=A + B", &[("CN", "A")]),
            ("A + B = c", &[("B", "c")]),
            ("CN=a,,O=b", &[("CN", "a"), ("O", "b")]),
            ("CN=a,O", &[("CN", "a")]),
            ("CN=a, CN=b", &[("CN", "b")]),
            // Spaces.
            ("CN = Example ,  O =  A  B  ", &[("CN", "Example"), ("O", "A  B")]),
            ("C N = a", &[("C N", "a")]),
            ("CN=a =b", &[("CN", "a =b")]),
            ("CN=a   ;O=b", &[("CN", "a"), ("O", "b")]),
            ("\u{feff}\nCN=a\tb\t", &[("CN", "a\tb")]),
            ("\u{85}CN=a", &[("\u{85}CN", "a")]),
            // Quotes.
            (r#"CN=a, O=" b ""#, &[("CN", "a"), ("O", " b ")]),
            (r#"CN="a, O=b"#, &[("CN", "a, O=b")]),
            (r#"CN=a" "b"#, &[("CN", "a b")]),
            (r#"CN="say ""hi""""#, &[("CN", "say hi")]),
            (r#" "CN"=a"#, &[("CN", "a")]),
            (r#"CN="a\"b""#, &[("CN", r"a\b")]),
            // Escapes: a character, or what `parseInt` makes of the next two.
            (r"CN=a\, b", &[("CN", "a, b")]),
            (r#"CN=a\"b"#, &[("CN", "a\"b")]),
            (r"CN=a\2C b", &[("CN", "a, b")]),
            (r"CN=\e9t\E9", &[("CN", "été")]),
            (r"CN=\c3\a9", &[("CN", "Ã©")]),
            (r"CN=a\1g, O=b", &[("CN", "a\u{1}"), ("O", "b")]),
            (r"CN=a\ 1, O=b", &[("CN", "a\u{1}"), ("O", "b")]),
            (r"CN=a\ g, O=b", &[("CN", "a g"), ("O", "b")]),
            (r"CN=a\-1, O=b", &[("CN", "a\u{ffff}"), ("O", "b")]),
            (r"CN=a\+1x", &[("CN", "a\u{1}x")]),
            (r"CN=a\0x4", &[("CN", "a0x4")]),
            (r"CN=\😀, O=😀", &[("CN", "😀"), ("O", "😀")]),
            // One that the end cuts short takes the last part with it.
            (r"CN=a\", &[]),
            (r"CN=x, O=a\c", &[("CN", "x")]),
            (r"CN=x, O=a\z", &[("CN", "x"), ("O", "az")]),
        ];
        let units = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
        for (name, parts) in cases {
            let expected = parts.iter().map(|(key, value)| (units(key), units(value))).collect();
            assert_eq!(parse(name), expected, "{name:?}");
        }
    }
}
