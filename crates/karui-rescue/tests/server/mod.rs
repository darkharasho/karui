//! A web server on a loopback port that answers fixed paths.
// Not every test uses all of it.
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct Reply {
    pub status: u16,
    /// Whole lines, without the line end.
    pub headers: Vec<String>,
    pub body: Vec<u8>,
    /// What `Content-Length` says, if not the body's length. The connection closes after the body.
    pub length: Option<usize>,
    /// Makes this file after half of the body, and sends no more until the client is gone.
    pub stall: Option<PathBuf>,
}

impl Reply {
    pub fn ok(body: impl Into<Vec<u8>>) -> Reply {
        Reply { status: 200, body: body.into(), ..Reply::default() }
    }

    pub fn redirect(to: &str) -> Reply {
        Reply { status: 302, headers: vec![format!("Location: {to}")], ..Reply::default() }
    }
}

pub struct Server {
    address: SocketAddr,
    replies: Arc<Mutex<HashMap<String, Reply>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let replies = Arc::<Mutex<HashMap<String, Reply>>>::default();
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let (table, log) = (replies.clone(), asked.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (table, log) = (table.clone(), log.clone());
                std::thread::spawn(move || {
                    let _ = answer(stream, &table, &log);
                });
            }
        });
        Server { address, replies, asked }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    pub fn on(&self, path: &str, reply: Reply) {
        self.replies.lock().unwrap().insert(path.to_owned(), reply);
    }

    /// The paths asked for, in order.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

fn answer(mut stream: TcpStream, table: &Mutex<HashMap<String, Reply>>, log: &Mutex<Vec<String>>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut line = String::new();
    while reader.read_line(&mut line)? > 2 {
        line.clear();
    }
    let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
    log.lock().unwrap().push(path.clone());
    let missing = Reply { status: 404, ..Reply::default() };
    let reply = table.lock().unwrap().get(&path).cloned().unwrap_or(missing);
    write!(stream, "HTTP/1.1 {} x\r\nConnection: close\r\n", reply.status)?;
    write!(stream, "Content-Length: {}\r\n", reply.length.unwrap_or(reply.body.len()))?;
    for header in &reply.headers {
        write!(stream, "{header}\r\n")?;
    }
    stream.write_all(b"\r\n")?;
    let Some(stalled) = &reply.stall else {
        stream.write_all(&reply.body)?;
        // Windows can reset a connection that is closed with data on its way: the client closes first.
        stream.shutdown(Shutdown::Write)?;
        return std::io::copy(&mut reader, &mut std::io::sink()).map(drop);
    };
    stream.write_all(&reply.body[..reply.body.len() / 2])?;
    stream.flush()?;
    std::fs::write(stalled, "")?;
    // Ends when the client does.
    reader.read_line(&mut line).map(drop)
}
