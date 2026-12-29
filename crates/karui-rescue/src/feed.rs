//! The app's update feed: the newest release on the `electron` channel, found as electron-updater
//! 6.8.9 does (`GitHubProvider`, `GenericProvider`), whichever channel the installed app follows.

use std::io::Read;
use std::net::IpAddr;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use url::{Host, Url};
use yaml_rust2::{Yaml, YamlLoader};

const CHANNEL: &str = "electron";
const GITHUB: &str = "https://github.com";
/// A channel file is under 1 KB, plus release notes.
const MAX_TEXT: u64 = 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const CONNECT: Duration = Duration::from_secs(20);
/// The longest silence in an answer.
const SILENCE: Duration = Duration::from_secs(60);

/// A build of the app that can be downloaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
    /// In base64, as in the channel file.
    pub sha512: String,
    /// In bytes, if the channel file says.
    pub size: Option<u64>,
}

enum Provider {
    GitHub { owner: String, repo: String },
    Generic { url: Url },
}

fn yaml(text: &str) -> Result<Yaml> {
    let documents = YamlLoader::load_from_str(text).context("it is not YAML")?;
    documents.into_iter().next().context("it is empty")
}

fn update_config(app_update_yml: &str) -> Result<Yaml> {
    // Without the parser's own error, which can quote the text, and so the publisher.
    yaml(app_update_yml).ok().context("app-update.yml is not YAML")
}

fn provider(app_update_yml: &str) -> Result<Provider> {
    let config = update_config(app_update_yml)?;
    let field = |key: &str| config[key].as_str().with_context(|| format!("app-update.yml has no {key}"));
    match field("provider")? {
        "github" => {
            // Both become parts of an address the user is sent to.
            let part = |key: &str| {
                let value = field(key)?;
                let is_plain = value.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
                ensure!(is_plain && value.contains(|c| c != '.'), "app-update.yml has a strange {key}");
                Ok(value.to_owned())
            };
            let host = config["host"].as_str().unwrap_or("github.com");
            ensure!(host == "github.com", "only github.com is supported, not {host}");
            Ok(Provider::GitHub { owner: part("owner")?, repo: part("repo")? })
        }
        "generic" => {
            let mut url = Url::parse(field("url")?).context("app-update.yml has a wrong url")?;
            ensure!(is_allowed(&url, true), "{url} is not an https address");
            // So that joining a file name to it appends.
            if !url.path().ends_with('/') {
                url.set_path(&format!("{}/", url.path()));
            }
            Ok(Provider::Generic { url })
        }
        other => bail!("the update provider {other} is not supported"),
    }
}

/// Where a user can download the app that has this `app-update.yml`.
pub fn release_page(app_update_yml: &str) -> Option<String> {
    Some(match provider(app_update_yml).ok()? {
        Provider::GitHub { owner, repo } => format!("{GITHUB}/{owner}/{repo}/releases/latest"),
        Provider::Generic { url } => url.into(),
    })
}

/// Who may sign an update of the app that has this `app-update.yml`. `None` if it doesn't say.
/// Never print them, nor put them in an error: they can be a person's name.
pub fn publisher_names(app_update_yml: &str) -> Result<Option<Vec<String>>> {
    let config = update_config(app_update_yml)?;
    let config = config.as_hash().context("app-update.yml has no fields")?;
    let text = |name: &Yaml| name.as_str().map(str::to_owned);
    let names = match config.get(&Yaml::String("publisherName".into())) {
        None | Some(Yaml::Null) => return Ok(None),
        Some(Yaml::Array(names)) => names.iter().map(text).collect(),
        Some(name) => text(name).map(|name| vec![name]),
    };
    names.context("app-update.yml has a strange publisherName").map(Some)
}

/// The newest release on the `electron` channel. `app_update_yml` is the text of the installed
/// app's `app-update.yml`.
pub fn electron_release(app_update_yml: &str) -> Result<Release> {
    release_from(&provider(app_update_yml)?, GITHUB)
}

fn release_from(provider: &Provider, github: &str) -> Result<Release> {
    let system = if cfg!(windows) { "" } else { "-linux" };
    let channel_file = format!("{CHANNEL}{system}.yml");
    match provider {
        Provider::GitHub { owner, repo } => {
            let releases = format!("{github}/{owner}/{repo}/releases");
            // Not the API, whose limit is shared by everybody behind one address.
            let answer = text(&Url::parse(&format!("{releases}/latest"))?, Some("application/json"))?;
            let answer: serde_json::Value = serde_json::from_str(&answer).context("GitHub named no newest release")?;
            let tag = answer.get("tag_name").and_then(|tag| tag.as_str()).context("GitHub named no newest release")?;
            // Each is one part of the path, whatever is in it.
            let file = |name: &str| {
                let mut url = Url::parse(&format!("{releases}/download"))?;
                url.path_segments_mut().ok().context("a wrong address")?.push(tag).push(name);
                Ok(url)
            };
            let channel = text(&file(&channel_file)?, None)?;
            // GitHub has a `-` for each space in the name of an uploaded file.
            parse(&channel, is_loopback(&Url::parse(&releases)?), |name| file(&name.replace(' ', "-")))
        }
        Provider::Generic { url } => parse(&text(&url.join(&channel_file)?, None)?, is_loopback(url), |name| Ok(url.join(name)?)),
    }
    .with_context(|| format!("reading {channel_file}"))
}

/// Reads a channel file, whose files `locate` finds the addresses of. `loopback`: it is from this
/// computer, so they may be too.
fn parse(channel_file: &str, loopback: bool, locate: impl Fn(&str) -> Result<Url>) -> Result<Release> {
    let channel = yaml(channel_file)?;
    let version = channel["version"].as_str().context("it has no version")?;
    let extension = if cfg!(windows) { ".exe" } else { ".appimage" };
    let is_ours = |file: &&Yaml| file["url"].as_str().is_some_and(|url| url.to_ascii_lowercase().ends_with(extension));
    let files = channel["files"].as_vec().map(Vec::as_slice).unwrap_or_default();
    let file = files.iter().find(is_ours).context("it lists no build for this system")?;
    let url = locate(file["url"].as_str().unwrap_or_default())?;
    ensure!(is_allowed(&url, loopback), "{url} is not an https address");
    let sha512 = file["sha512"].as_str().context("it has no checksum")?;
    ensure!(decode_sha512(sha512).is_some(), "it has no proper checksum");
    let size = file["size"].as_i64().and_then(|size| u64::try_from(size).ok());
    Ok(Release { version: version.to_owned(), url: url.into(), sha512: sha512.to_owned(), size })
}

pub(crate) fn decode_sha512(text: &str) -> Option<[u8; 64]> {
    base64::engine::general_purpose::STANDARD.decode(text).ok()?.try_into().ok()
}

/// https, or anything over a loopback address, which only this computer answers on, if `loopback`.
fn is_allowed(url: &Url, loopback: bool) -> bool {
    url.scheme() == "https" || (loopback && url.scheme() == "http" && is_loopback(url))
}

fn is_loopback(url: &Url) -> bool {
    let address: Option<IpAddr> = match url.host() {
        Some(Host::Ipv4(address)) => Some(address.into()),
        Some(Host::Ipv6(address)) => Some(address.into()),
        // A name can lead anywhere.
        _ => None,
    };
    address.is_some_and(|address| address.is_loopback())
}

/// Asks for `url` and follows redirects, a few and only to allowed addresses.
pub(crate) fn get(url: &Url, accept: Option<&str>) -> Result<ureq::Response> {
    // Proxies aside, this is all a request needs: no cookies, no credentials.
    let agent = ureq::AgentBuilder::new().redirects(0).timeout_connect(CONNECT).timeout_read(SILENCE).build();
    let mut url = url.clone();
    let loopback = is_loopback(&url);
    for _ in 0..=MAX_REDIRECTS {
        ensure!(is_allowed(&url, loopback), "{url} is not an https address");
        let mut request = agent.request_url("GET", &url);
        if let Some(accept) = accept {
            request = request.set("Accept", accept);
        }
        let response = match request.call() {
            Ok(response) => response,
            Err(ureq::Error::Status(status, _)) => bail!("{url} answered {status}"),
            // Its text has the address already.
            Err(err) => return Err(err.into()),
        };
        if response.status() < 300 {
            return Ok(response);
        }
        let to = response.header("location").with_context(|| format!("{url} answered {}", response.status()))?;
        url = url.join(to).with_context(|| format!("{url} leads to a wrong address"))?;
    }
    bail!("{url} was reached by too many redirects")
}

fn text(url: &Url, accept: Option<&str>) -> Result<String> {
    let mut text = String::new();
    let read = get(url, accept)?.into_reader().take(MAX_TEXT + 1).read_to_string(&mut text);
    read.with_context(|| format!("reading {url}"))?;
    ensure!(text.len() as u64 <= MAX_TEXT, "{url} is too large");
    Ok(text)
}

#[cfg(test)]
#[path = "../tests/server/mod.rs"]
mod server;

#[cfg(test)]
mod tests {
    use super::server::{Reply, Server};
    use super::*;

    const GITHUB_YML: &str = "owner: someone\nrepo: hml\nprovider: github\nreleaseType: draft\nchannel: karui\nupdaterCacheDirName: hml-updater\npublisherName:\n  - Somebody\n";

    fn hash() -> String {
        base64::engine::general_purpose::STANDARD.encode([7; 64])
    }

    /// Both systems' files, as one release has them.
    fn channel() -> String {
        let hash = hash();
        format!(
            "version: 1.2.3\nfiles:\n  - url: notes.txt\n    sha512: x\n  - url: hml electron-1.2.3.AppImage\n    sha512: {hash}\n    size: 12\n    \
             blockMapSize: 1\n  - url: hml electron-1.2.3.exe\n    sha512: {hash}\n    size: 12\npath: other\nreleaseDate: '2026-01-01T00:00:00.000Z'\n"
        )
    }

    fn channel_file() -> &'static str {
        if cfg!(windows) { "electron.yml" } else { "electron-linux.yml" }
    }

    fn release(url: String) -> Release {
        Release { version: "1.2.3".into(), url, sha512: hash(), size: Some(12) }
    }

    fn file() -> &'static str {
        if cfg!(windows) { "electron-1.2.3.exe" } else { "electron-1.2.3.AppImage" }
    }

    #[test]
    fn github_is_asked_as_electron_updater_asks() {
        let server = Server::start();
        // github.com redirects to the tag's page, which is JSON when that is asked for.
        server.on("/someone/hml/releases/latest", Reply::redirect("/someone/hml/releases/tag/v1.2.3"));
        server.on("/someone/hml/releases/tag/v1.2.3", Reply::ok(r#"{"id":1,"tag_name":"v1.2.3"}"#));
        let base = "/someone/hml/releases/download/v1.2.3";
        server.on(&format!("{base}/{}", channel_file()), Reply::ok(channel()));
        let found = release_from(&provider(GITHUB_YML).unwrap(), &server.url("")).unwrap();
        assert_eq!(found, release(server.url(&format!("{base}/hml-{}", file()))));
        assert_eq!(release_page(GITHUB_YML).unwrap(), "https://github.com/someone/hml/releases/latest");
    }

    #[test]
    fn a_tag_or_name_from_github_stays_one_part_of_the_path() {
        let server = Server::start();
        server.on("/someone/hml/releases/latest", Reply::ok(r#"{"tag_name":"../../other/v1"}"#));
        assert!(release_from(&provider(GITHUB_YML).unwrap(), &server.url("")).is_err());
        assert_eq!(server.asked()[1], format!("/someone/hml/releases/download/..%2F..%2Fother%2Fv1/{}", channel_file()));
    }

    #[test]
    fn a_plain_server_has_its_files_beside_the_channel_file() {
        let server = Server::start();
        server.on(&format!("/a/b/{}", channel_file()), Reply::ok(channel()));
        for end in ["", "/"] {
            let yml = format!("provider: generic\nurl: {}{end}\n", server.url("/a/b"));
            assert_eq!(electron_release(&yml).unwrap(), release(server.url(&format!("/a/b/hml%20{}", file()))));
            assert_eq!(release_page(&yml).unwrap(), server.url("/a/b/"));
        }
    }

    #[test]
    fn only_https_and_loopback_addresses_are_asked() {
        let allowed = |url: &str, loopback| is_allowed(&Url::parse(url).unwrap(), loopback);
        assert!(allowed("https://example.com/x", false));
        assert!(allowed("http://127.0.0.1:8/x", true) && allowed("http://[::1]/x", true));
        for url in ["http://example.com", "http://localhost", "http://127.0.0.1.example.com", "http://10.0.0.1", "file:///x", "ftp://127.0.0.1"] {
            assert!(!allowed(url, true), "{url}");
        }
        // An https server can't send anyone to a service of their own computer.
        assert!(!allowed("http://127.0.0.1/", false));
        assert!(electron_release("provider: generic\nurl: http://example.com/x\n").is_err());
        assert!(parse(&channel(), true, |_| Ok(Url::parse("http://example.com/x")?)).is_err());
        // Nor can its channel file; one on this computer can.
        let local = |_: &str| Ok(Url::parse("http://127.0.0.1:8/x")?);
        assert!(parse(&channel(), false, local).is_err());
        assert!(parse(&channel(), true, local).is_ok());

        let server = Server::start();
        server.on("/away", Reply::redirect("http://example.com/x"));
        let error = get(&Url::parse(&server.url("/away")).unwrap(), None).unwrap_err();
        assert!(error.to_string().contains("http://example.com/x is not an https address"), "{error}");
    }

    #[test]
    fn redirects_and_sizes_have_a_limit() {
        let server = Server::start();
        let url = |path: &str| Url::parse(&server.url(path)).unwrap();
        server.on("/round", Reply::redirect("/round"));
        assert!(get(&url("/round"), None).is_err());
        assert_eq!(server.asked().len(), MAX_REDIRECTS + 1);
        server.on("/nowhere", Reply { status: 302, ..Reply::default() });
        assert!(get(&url("/nowhere"), None).is_err());
        assert!(get(&url("/missing"), None).unwrap_err().to_string().contains("404"));
        server.on("/large", Reply::ok(vec![b' '; MAX_TEXT as usize + 1]));
        assert!(text(&url("/large"), None).unwrap_err().to_string().contains("too large"));
        server.on("/cut", Reply { length: Some(9), ..Reply::ok("version") });
        assert!(text(&url("/cut"), None).is_err());
    }

    #[test]
    fn a_channel_file_without_what_is_needed_is_refused() {
        let locate = |name: &str| Ok(Url::parse("https://example.com/")?.join(name)?);
        let good = channel();
        assert!(parse(&good, false, locate).is_ok());
        let without_size = good.replace("    size: 12\n", "");
        assert_eq!(parse(&without_size, false, locate).unwrap().size, None);
        for bad in [
            String::new(),
            "<!DOCTYPE html><html></html>".to_owned(),
            "version: 1.2.3\n".to_owned(),
            good.replace(&hash(), "c2hvcnQ="),
            good.replace("sha512:", "sha256:"),
            good.replace("version:", "v:"),
            good.replace(".AppImage", ".deb").replace(".exe", ".msi"),
            "files: [[[[".to_owned(),
        ] {
            assert!(parse(&bad, false, locate).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_strange_app_update_yml_gives_no_address() {
        for yml in [
            "",
            "provider: s3\nbucket: x\n",
            "provider: github\nowner: a/b\nrepo: hml\n",
            "provider: github\nowner: a\nrepo: ..\n",
            "provider: github\nowner: a\n",
            "provider: github\nowner: a\nrepo: b\nhost: example.com\n",
            "provider: generic\nurl: 'javascript:alert(1)'\n",
            "provider: generic\nurl: x\n",
        ] {
            assert_eq!(release_page(yml), None, "{yml}");
            assert!(electron_release(yml).is_err(), "{yml}");
        }
    }

    #[test]
    fn publisher_names_are_a_text_or_a_list() {
        let names = |value: &str| publisher_names(&format!("provider: generic\npublisherName: {value}\nchannel: karui\n"));
        let some = |names: &[&str]| Some(names.iter().map(|&name| name.to_owned()).collect::<Vec<_>>());
        assert_eq!(names("Example").unwrap(), some(&["Example"]));
        assert_eq!(names("'Example, Inc.'").unwrap(), some(&["Example, Inc."]));
        assert_eq!(names("\n  - Example\n  - CN=Other").unwrap(), some(&["Example", "CN=Other"]));
        assert_eq!(names("''").unwrap(), some(&[""]));
        // Nobody will do.
        assert_eq!(names("[]").unwrap(), some(&[]));
        for none in ["", "~", "null"] {
            assert_eq!(names(none).unwrap(), None, "{none}");
        }
        assert_eq!(publisher_names("provider: generic\n").unwrap(), None);
    }

    #[test]
    fn strange_publisher_names_are_an_error_that_does_not_show_them() {
        for value in ["12345", "1.2345", "true", "[Example, 12345]", "[Example, null]", "{Example: 12345}", "!!float Example", "*Example", "[Example", "{Example: 1, Example: 2}"] {
            let yml = format!("provider: generic\nurl: https://example.com/\npublisherName: {value}\n");
            // The address is asked for first, from the same text.
            for error in [publisher_names(&yml).err(), provider(&yml).err()].into_iter().flatten() {
                let text = format!("{error:?} {error:#}");
                assert!(text.contains("app-update.yml") && !text.contains("Example") && !text.contains("2345"), "{value}");
            }
            assert!(publisher_names(&yml).is_err(), "{value}");
        }
        assert!(publisher_names("").is_err() && publisher_names("Example").is_err());
    }
}
