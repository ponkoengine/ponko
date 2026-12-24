//! The connection to `dx`, which hands out its patches over a WebSocket: as
//! much of one as listening on this computer takes.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;

use serde_json::Value;

/// Tells `dx` which game it makes patches for, and gives each to `take`,
/// until `dx` is gone.
///
/// # Errors
/// If the connection can't be made or breaks.
pub fn listen(address: &str, main: u64, pid: u64, take: &mut dyn FnMut(Value)) -> std::io::Result<()> {
    let mut stream = TcpStream::connect(address)?;
    write!(
        stream,
        "GET /_dioxus?aslr_reference={main}&build_id=0&pid={pid} HTTP/1.1\r\nHost: {address}\r\n\
         Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: cG9ua28gcnVuIC0taG90IQ==\r\n\r\n"
    )?;
    let mut read = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    read.read_line(&mut line)?;
    if !line.contains(" 101 ") {
        return Err(std::io::Error::other(format!("dx answered {}", line.trim())));
    }
    while line.trim() != "" {
        line.clear();
        read.read_line(&mut line)?;
    }
    let mut message = Vec::new();
    loop {
        let (last, kind, part) = frame(&mut read)?;
        match kind {
            0..=2 => {
                message.extend(part);
                if last {
                    if let Ok(value) = serde_json::from_slice(&message) {
                        take(value);
                    }
                    message.clear();
                }
            }
            8 => return Ok(()),
            // A ping, answered with the same (which a client has to mask;
            // with zeros it stays as it is).
            9 if part.len() < 126 => {
                let mut pong = vec![0x8a, 0x80 | part.len() as u8, 0, 0, 0, 0];
                pong.extend(part);
                stream.write_all(&pong)?;
            }
            _ => {}
        }
    }
}

/// One frame: whether the message ends with it, its kind and what is in it.
fn frame(read: &mut impl Read) -> std::io::Result<(bool, u8, Vec<u8>)> {
    let mut head = [0; 2];
    read.read_exact(&mut head)?;
    let len = match head[1] & 0x7f {
        126 => {
            let mut len = [0; 2];
            read.read_exact(&mut len)?;
            u64::from(u16::from_be_bytes(len))
        }
        127 => {
            let mut len = [0; 8];
            read.read_exact(&mut len)?;
            u64::from_be_bytes(len)
        }
        short => u64::from(short),
    };
    let mut part = Vec::new();
    // As much as there is: a wrong length must not ask for all the memory.
    if read.take(len).read_to_end(&mut part)? as u64 != len {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok((head[0] & 0x80 != 0, head[0] & 0x0f, part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_of_every_length_are_read() {
        for len in [3_usize, 300, 70_000] {
            let mut bytes = vec![0x81];
            match len {
                0..126 => bytes.push(len as u8),
                126..65_536 => {
                    bytes.push(126);
                    bytes.extend((len as u16).to_be_bytes());
                }
                _ => {
                    bytes.push(127);
                    bytes.extend((len as u64).to_be_bytes());
                }
            }
            bytes.extend(vec![b'x'; len]);
            let (last, kind, part) = frame(&mut &bytes[..]).unwrap();
            assert_eq!((last, kind, part.len()), (true, 1, len));
            assert!(frame(&mut &bytes[..bytes.len() - 1]).is_err());
        }
    }
}
