//! WHATWG URLs for `internal/web/url.js`, on the `url` crate (whose `quirks` module is the URL
//! Standard's API: getters, setters and their quirks).
//!
//! - `urlParse(input, base?)`: the URL's parts `{ href, origin, protocol, username, password,
//!   host, hostname, port, pathname, search, hash }`, or `null` if it does not parse;
//! - `urlSet(href, part, value)`: the parts after setting `part` (one of the above but `origin`) on
//!   the URL `href`. Setters ignore values they cannot use, as the standard says; only an invalid
//!   `href` gives `null`;
//! - `urlSearchParse(query)`: `application/x-www-form-urlencoded` parsing, as `[name, value]` pairs;
//! - `urlSearchSerialize(pairs)`: the inverse;
//! - `urlDomainToASCII(domain)`, `urlDomainToUnicode(domain)`: the domain as a URL host (ASCII,
//!   or with its punycode labels decoded), or `''` if it is not a valid host, as Node's
//!   `url.domainToASCII`/`url.domainToUnicode`.

use url::{form_urlencoded, quirks, Url};

use super::{OpError, OpRegistry, OpState, OpValue};

pub(super) fn register(registry: &mut OpRegistry) {
    registry.sync("urlParse", parse);
    registry.sync("urlSet", set);
    registry.sync("urlSearchParse", search_parse);
    registry.sync("urlSearchSerialize", search_serialize);
    registry.sync("urlDomainToASCII", |_, args| domain(args, false));
    registry.sync("urlDomainToUnicode", |_, args| domain(args, true));
}

/// Node's rule: the domain set as the hostname of `ws://x`; `''` if that fails.
fn domain(args: Vec<OpValue>, unicode: bool) -> Result<OpValue, OpError> {
    let Some(OpValue::String(domain)) = args.first() else {
        return Err(bad_args("urlDomainTo*(domain: string)"));
    };
    if domain.is_empty() {
        return Ok(OpValue::String(String::new()));
    }
    let mut url = Url::parse("ws://x").expect("a valid URL");
    if quirks::set_hostname(&mut url, domain).is_err() {
        return Ok(OpValue::String(String::new()));
    }
    let host = quirks::hostname(&url).to_owned();
    Ok(OpValue::String(if unicode {
        idna::domain_to_unicode(&host).0
    } else {
        host
    }))
}

fn bad_args(usage: &str) -> OpError {
    OpError::with_code("ERR_INVALID_ARG_TYPE", usage)
}

fn parts(url: &Url) -> OpValue {
    let s = |v: &str| OpValue::String(v.to_owned());
    OpValue::Object(vec![
        ("href".into(), s(quirks::href(url))),
        ("origin".into(), OpValue::String(quirks::origin(url))),
        ("protocol".into(), s(quirks::protocol(url))),
        ("username".into(), s(quirks::username(url))),
        ("password".into(), s(quirks::password(url))),
        ("host".into(), s(quirks::host(url))),
        ("hostname".into(), s(quirks::hostname(url))),
        ("port".into(), s(quirks::port(url))),
        ("pathname".into(), s(quirks::pathname(url))),
        ("search".into(), s(quirks::search(url))),
        ("hash".into(), s(quirks::hash(url))),
    ])
}

fn parse(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let usage = || bad_args("urlParse(input: string, base?: string)");
    let input = match args.first() {
        Some(OpValue::String(input)) => input,
        _ => return Err(usage()),
    };
    let base = match args.get(1) {
        None | Some(OpValue::Undefined) => None,
        Some(OpValue::String(base)) => match Url::parse(base) {
            Ok(base) => Some(base),
            Err(_) => return Ok(OpValue::Null),
        },
        Some(_) => return Err(usage()),
    };
    Ok(match Url::options().base_url(base.as_ref()).parse(input) {
        Ok(url) => parts(&url),
        Err(_) => OpValue::Null,
    })
}

fn set(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (Some(OpValue::String(href)), Some(OpValue::String(part)), Some(OpValue::String(value))) =
        (args.first(), args.get(1), args.get(2))
    else {
        return Err(bad_args(
            "urlSet(href: string, part: string, value: string)",
        ));
    };
    let Ok(mut url) = Url::parse(href) else {
        return Ok(OpValue::Null);
    };
    // The setters' errors mean "ignored", which the standard asks for.
    match part.as_str() {
        "href" => {
            if quirks::set_href(&mut url, value).is_err() {
                return Ok(OpValue::Null);
            }
        }
        "protocol" => drop(quirks::set_protocol(&mut url, value)),
        "username" => drop(quirks::set_username(&mut url, value)),
        "password" => drop(quirks::set_password(&mut url, value)),
        "host" => drop(quirks::set_host(&mut url, value)),
        "hostname" => drop(quirks::set_hostname(&mut url, value)),
        "port" => drop(quirks::set_port(&mut url, value)),
        "pathname" => quirks::set_pathname(&mut url, value),
        "search" => quirks::set_search(&mut url, value),
        "hash" => quirks::set_hash(&mut url, value),
        other => {
            return Err(OpError::with_code(
                "ERR_INVALID_ARG_VALUE",
                format!("urlSet: no URL part {other:?}"),
            ))
        }
    }
    Ok(parts(&url))
}

fn search_parse(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let Some(OpValue::String(query)) = args.first() else {
        return Err(bad_args("urlSearchParse(query: string)"));
    };
    Ok(OpValue::Array(
        form_urlencoded::parse(query.as_bytes())
            .map(|(name, value)| {
                OpValue::Array(vec![
                    OpValue::String(name.into_owned()),
                    OpValue::String(value.into_owned()),
                ])
            })
            .collect(),
    ))
}

fn search_serialize(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let usage = || bad_args("urlSearchSerialize(pairs: [string, string][])");
    let Some(OpValue::Array(pairs)) = args.first() else {
        return Err(usage());
    };
    let mut serializer = form_urlencoded::Serializer::new(String::new());
    for pair in pairs {
        match pair {
            OpValue::Array(pair) => match pair.as_slice() {
                [OpValue::String(name), OpValue::String(value)] => {
                    serializer.append_pair(name, value);
                }
                _ => return Err(usage()),
            },
            _ => return Err(usage()),
        }
    }
    Ok(OpValue::String(serializer.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RuntimeOptions;

    fn state() -> OpState {
        OpState::new(RuntimeOptions {
            argv: vec![],
            exec_path: "x".into(),
            cwd: ".".into(),
            errors: Default::default(),
        })
    }

    fn field(parts: &OpValue, name: &str) -> String {
        let OpValue::Object(fields) = parts else {
            panic!("{parts:?}")
        };
        match fields.iter().find(|(k, _)| k == name) {
            Some((_, OpValue::String(v))) => v.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn relative_file_url() {
        let parts = parse(
            &mut state(),
            vec![
                OpValue::String("../a?b=1#c".into()),
                OpValue::String("file:///x/y/z".into()),
            ],
        )
        .unwrap();
        assert_eq!(field(&parts, "href"), "file:///x/a?b=1#c");
        assert_eq!(field(&parts, "origin"), "null");
        assert_eq!(field(&parts, "pathname"), "/x/a");
    }

    #[test]
    fn invalid_input_or_base_is_null() {
        let mut state = state();
        assert_eq!(
            parse(&mut state, vec![OpValue::String("nope".into())]).unwrap(),
            OpValue::Null
        );
        assert_eq!(
            parse(
                &mut state,
                vec![OpValue::String("/a".into()), OpValue::String("nope".into())]
            )
            .unwrap(),
            OpValue::Null
        );
    }

    #[test]
    fn search_round_trip() {
        let mut state = state();
        let pairs = search_parse(
            &mut state,
            vec![OpValue::String("b=%20x+y&a=%C3%A9".into())],
        )
        .unwrap();
        let serialized = search_serialize(&mut state, vec![pairs]).unwrap();
        assert_eq!(serialized, OpValue::String("b=+x+y&a=%C3%A9".into()));
    }
}
