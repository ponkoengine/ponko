//! Opening sockets, with errors that say what to do about them.

use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};

use ponko_base::error::{Error, ErrorKind};

/// The addresses `addr` names: at least one.
pub(super) fn resolve(addr: impl ToSocketAddrs) -> Result<Vec<SocketAddr>, Error> {
    if cfg!(target_arch = "wasm32") {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "a browser can't open network sockets: a web game can't host, and joins with join_web and the ws:// or wss:// URL of a host that accepts browsers (accept_web), or over WebRTC",
        ));
    }
    let found: Vec<SocketAddr> = match addr.to_socket_addrs() {
        Ok(found) => found.collect(),
        Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
            return Err(Error::new(
                ErrorKind::Invalid,
                format!(
                    "not a network address ({e}): write a name or number and a port, such as \"192.168.1.20:7777\""
                ),
            ));
        }
        Err(e) => {
            return Err(Error::new(
                ErrorKind::Network,
                format!("could not look up the address: check its spelling and this machine's connection ({e})"),
            ));
        }
    };
    if found.is_empty() {
        return Err(Error::new(ErrorKind::Network, "the address belongs to no machine"));
    }
    Ok(found)
}

/// A UDP socket on `addr` that never blocks.
pub(super) fn udp(addr: impl ToSocketAddrs) -> Result<UdpSocket, Error> {
    let addrs = resolve(addr)?;
    let open = || {
        let socket = UdpSocket::bind(&addrs[..])?;
        socket.set_nonblocking(true)?;
        Ok(socket)
    };
    open().map_err(|e| refused(e, addrs[0]))
}

/// A listener for browser players on `addr`.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn web(addr: impl ToSocketAddrs) -> Result<super::websocket::WebListener, Error> {
    let addrs = resolve(addr)?;
    super::websocket::WebListener::bind(&addrs[..]).map_err(|e| refused(e, addrs[0]))
}

/// Why no socket could be opened on `addr`.
fn refused(e: io::Error, addr: SocketAddr) -> Error {
    let port = addr.port();
    let message = match e.kind() {
        io::ErrorKind::AddrInUse => {
            format!("port {port} is in use: another copy of the game may be running (port 0 takes any free one)")
        }
        io::ErrorKind::AddrNotAvailable => format!(
            "{} is not an address of this machine: use 0.0.0.0 to listen on all of them",
            addr.ip()
        ),
        io::ErrorKind::PermissionDenied if (1..1024).contains(&port) => {
            format!("port {port} needs administrator rights: use one from 1024 on")
        }
        _ => return Error::socket(e).context(format!("could not open {addr}")),
    };
    Error::new(ErrorKind::Network, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_port_is_named_with_its_likely_cause() {
        let first = udp("127.0.0.1:0").unwrap();
        let addr = first.local_addr().unwrap();
        let error = udp(addr).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Network);
        assert!(
            error.message().starts_with(&format!("port {} is in use", addr.port())),
            "{error}"
        );
        #[cfg(not(target_arch = "wasm32"))]
        {
            let first = web("127.0.0.1:0").unwrap();
            assert!(web(first.local_addr().unwrap()).is_err());
        }
    }

    #[test]
    fn an_address_without_a_port_says_what_one_looks_like() {
        let error = resolve("192.168.1.20").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Invalid);
        assert!(error.message().contains("192.168.1.20:7777"), "{error}");
    }

    #[test]
    fn privileged_ports_and_foreign_addresses_say_what_to_use() {
        let refused = |kind: io::ErrorKind, addr: &str| refused(kind.into(), addr.parse().unwrap());
        let error = refused(io::ErrorKind::PermissionDenied, "0.0.0.0:80");
        assert!(error.message().contains("use one from 1024 on"), "{error}");
        let error = refused(io::ErrorKind::AddrNotAvailable, "203.0.113.9:7777");
        assert!(error.message().contains("use 0.0.0.0"), "{error}");
        let error = refused(io::ErrorKind::PermissionDenied, "0.0.0.0:7777");
        assert_eq!(error.kind(), ErrorKind::Network);
        assert!(error.message().starts_with("could not open 0.0.0.0:7777"), "{error}");
    }
}
