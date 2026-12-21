//! The bench report the host posts at the first screen.

use std::io::{Read, Write};
use std::net::TcpListener;

use karui_host::bench::{first_screen, post_report, report_body, FirstScreen};

#[test]
fn report_body_has_the_probe_shape() {
    let v: serde_json::Value = serde_json::from_str(&report_body(432, 3)).unwrap();
    assert_eq!(v["engine"], "karui");
    assert_eq!(v["gridSinceLaunch"], 432);
    assert_eq!(v["errors"], 3);
}

#[test]
fn posts_the_body_to_the_path() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/report", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 1024];
        loop {
            let n = conn.read(&mut buf).unwrap();
            got.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&got).into_owned();
            if let Some(i) = text.find("\r\n\r\n")
                && text.len() >= i + 4 + 20
            {
                break;
            }
        }
        conn.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n").unwrap();
        String::from_utf8(got).unwrap()
    });
    post_report(&url, r#"{"errors":0,"x":1234}"#).unwrap();
    let request = server.join().unwrap();
    assert!(request.starts_with("POST /report HTTP/1.1\r\n"), "{request}");
    assert!(request.contains("Content-Length: 21\r\n"), "{request}");
    assert!(request.ends_with(r#"{"errors":0,"x":1234}"#), "{request}");
}

#[test]
fn rejects_a_url_that_is_not_http() {
    assert!(post_report("https://127.0.0.1:1/x", "{}").is_err());
}

#[test]
fn first_screen_waits_for_the_window() {
    assert_eq!(first_screen(&[(2, 12, false)]), FirstScreen::WaitingForWindow(2));
}

#[test]
fn first_screen_ready_when_shown() {
    assert_eq!(first_screen(&[(2, 12, true)]), FirstScreen::Ready(2));
}

#[test]
fn first_screen_not_yet_below_ten() {
    assert_eq!(first_screen(&[(2, 9, true)]), FirstScreen::NotYet);
}
