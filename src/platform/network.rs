//! Reaching other computers.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// The number Windows has for a ping without a reply in time, `IP_REQ_TIMED_OUT`.
pub const NO_REPLY: u32 = 11010;

#[cfg(test)]
pub use super::fake::{knock, ping};
#[cfg(not(test))]
pub use super::system::ping;

/// How long a web server needs to accept a connection, that is one way there and back. Nothing is sent.
#[cfg(not(test))]
pub fn knock(address: Ipv4Addr, longest: Duration) -> Result<Duration, io::ErrorKind> {
    connect((address, 443).into(), longest)
}

fn connect(address: SocketAddr, longest: Duration) -> Result<Duration, io::ErrorKind> {
    let start = Instant::now();
    TcpStream::connect_timeout(&address, longest).map_err(|error| error.kind())?;
    Ok(start.elapsed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_is_measured() {
        let longest = Duration::from_secs(5);
        let server = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = server.local_addr().unwrap();
        assert!(connect(address, longest).unwrap() < longest);
        drop(server);
        assert!(connect(address, longest).is_err(), "nobody listens there any more");
    }
}
