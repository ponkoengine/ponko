//! The way into a running game: the engine's control endpoint
//! (`ponko::control`, the one `ponko-mcp` uses), JSON lines over a local
//! socket, whose address and token the game leaves in a folder: one that only
//! this run knows, or the one for all games (`elsewhere.rs`).

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

/// How long a game may take to answer.
pub const PATIENCE: Duration = Duration::from_secs(2);

pub struct Remote {
    address: SocketAddr,
    stream: BufReader<TcpStream>,
    token: String,
    /// It has answered on this connection.
    heard: bool,
    next: u64,
    /// The start of an answer that hasn't come in full.
    half: String,
}

/// Why there is no answer.
#[derive(Debug)]
pub enum Silence {
    /// The game said no, and why.
    Refused(String),
    /// Nothing came in time: it is busy, or stuck.
    Late,
    Gone,
}

impl Remote {
    /// Connects to the game that registered itself in `folder`, if one has.
    pub fn find(folder: &Path) -> Option<Self> {
        let files = std::fs::read_dir(folder).ok()?.flatten();
        let file = files
            .map(|f| f.path())
            .find(|p| p.extension().is_some_and(|e| e == "json"))?;
        Self::open(&file)
    }

    /// Connects to the game that wrote `file`.
    pub fn open(file: &Path) -> Option<Self> {
        let about: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        let port = u16::try_from(about["port"].as_u64()?).ok()?;
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        Some(Self {
            address,
            stream: connect(address)?,
            heard: false,
            token: about["token"].as_str()?.to_string(),
            next: 1,
            half: String::new(),
        })
    }

    pub fn call(&mut self, method: &str, params: &Value) -> Result<Value, Silence> {
        match self.ask(method, params) {
            // The way into a browser's tab hangs up after each answer.
            Err(Silence::Gone) if self.heard => {
                self.stream = connect(self.address).ok_or(Silence::Gone)?;
                self.half.clear();
                self.heard = false;
                self.ask(method, params)
            }
            answer => answer,
        }
    }

    fn ask(&mut self, method: &str, params: &Value) -> Result<Value, Silence> {
        let id = self.next;
        self.next += 1;
        let mut line = json!({ "id": id, "token": self.token, "method": method, "params": params }).to_string();
        line.push('\n');
        let stream = self.stream.get_mut();
        stream.write_all(line.as_bytes()).map_err(|_| Silence::Gone)?;
        loop {
            match self.stream.read_line(&mut self.half) {
                Ok(0) => return Err(Silence::Gone),
                Ok(_) => {}
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    return Err(Silence::Late);
                }
                Err(_) => return Err(Silence::Gone),
            }
            let reply: Value = serde_json::from_str(&std::mem::take(&mut self.half)).map_err(|_| Silence::Gone)?;
            self.heard = true;
            // An answer that came too late for its question is passed over.
            if reply["id"] == id {
                return if reply["error"].is_null() {
                    Ok(reply["result"].clone())
                } else {
                    Err(Silence::Refused(reply["error"].as_str().unwrap_or("").to_string()))
                };
            }
        }
    }
}

fn connect(address: SocketAddr) -> Option<BufReader<TcpStream>> {
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(1)).ok()?;
    stream.set_read_timeout(Some(PATIENCE)).ok()?;
    Some(BufReader::new(stream))
}
