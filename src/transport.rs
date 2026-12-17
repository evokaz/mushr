//! Small blocking-connect, nonblocking-I/O transport used by connection workers.
//!
//! TLS uses the platform certificate and hostname verification provided by
//! `native-tls`. The connector is never configured to accept invalid
//! certificates or hostnames, and a TLS failure is returned to the caller
//! without falling back to plaintext.

use crate::config::{Security, WorldProfile};
use native_tls::{TlsConnector, TlsStream};
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    time::Duration,
};

#[derive(Debug)]
enum TransportStream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

/// A connected world stream. Connection establishment has a timeout; after
/// establishment, reads and writes are nonblocking so the application event
/// loop can continue to process terminal input and other sessions.
#[derive(Debug)]
pub struct Transport {
    stream: TransportStream,
    tls: bool,
}

impl Transport {
    pub fn connect(
        host: &str,
        port: u16,
        security: Security,
        timeout: Duration,
    ) -> io::Result<Self> {
        if host.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "host cannot be empty",
            ));
        }
        if port == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "port cannot be zero",
            ));
        }
        let addresses = (host, port).to_socket_addrs()?.collect::<Vec<_>>();
        if addresses.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "host resolved to no addresses",
            ));
        }
        let mut last_error = None;
        for address in addresses {
            match TcpStream::connect_timeout(&address, timeout) {
                Ok(stream) => {
                    return Self::from_tcp_stream_with_timeout(stream, host, security, timeout);
                }
                Err(error) => last_error = Some(error),
            }
        }
        Err(last_error.unwrap_or_else(|| {
            io::Error::new(io::ErrorKind::ConnectionRefused, "connection failed")
        }))
    }

    pub fn connect_profile(profile: &WorldProfile, timeout: Duration) -> io::Result<Self> {
        Self::connect(
            &profile.host,
            profile.port,
            profile.security.clone(),
            timeout,
        )
    }

    pub fn from_tcp_stream(stream: TcpStream, host: &str, security: Security) -> io::Result<Self> {
        Self::from_tcp_stream_with_timeout(stream, host, security, Duration::from_secs(8))
    }

    fn from_tcp_stream_with_timeout(
        stream: TcpStream,
        host: &str,
        security: Security,
        timeout: Duration,
    ) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        // A completed TCP connect does not impose a timeout on the TLS
        // handshake. Install one temporarily so a peer that accepts a socket
        // and then stops responding cannot hold a connection worker forever.
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        match security {
            Security::Plain => {
                stream.set_read_timeout(None)?;
                stream.set_write_timeout(None)?;
                stream.set_nonblocking(true)?;
                Ok(Self {
                    stream: TransportStream::Plain(stream),
                    tls: false,
                })
            }
            Security::Tls => {
                // `TlsConnector::new` enables native root certificates and
                // hostname validation. No insecure override is exposed here.
                let connector = TlsConnector::new().map_err(tls_error)?;
                let tls_stream = connector
                    .connect(host, stream)
                    .map_err(|error| match error {
                        native_tls::HandshakeError::Failure(error) => tls_error(error),
                        native_tls::HandshakeError::WouldBlock(_) => {
                            io::Error::new(io::ErrorKind::WouldBlock, "TLS handshake would block")
                        }
                    })?;
                tls_stream.get_ref().set_read_timeout(None)?;
                tls_stream.get_ref().set_write_timeout(None)?;
                tls_stream.get_ref().set_nonblocking(true)?;
                Ok(Self {
                    stream: TransportStream::Tls(Box::new(tls_stream)),
                    tls: true,
                })
            }
        }
    }

    pub fn is_tls(&self) -> bool {
        self.tls
    }
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.tcp_stream().local_addr()
    }
    pub fn peer_addr(&self) -> io::Result<SocketAddr> {
        self.tcp_stream().peer_addr()
    }

    pub fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        self.tcp_stream().set_nonblocking(nonblocking)
    }

    fn tcp_stream(&self) -> &TcpStream {
        match &self.stream {
            TransportStream::Plain(stream) => stream,
            TransportStream::Tls(stream) => stream.get_ref(),
        }
    }
}

fn tls_error(error: native_tls::Error) -> io::Error {
    io::Error::other(format!("TLS connection failed: {error}"))
}

impl Read for Transport {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match &mut self.stream {
            TransportStream::Plain(stream) => stream.read(buffer),
            TransportStream::Tls(stream) => stream.read(buffer),
        }
    }
}

impl Write for Transport {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match &mut self.stream {
            TransportStream::Plain(stream) => stream.write(buffer),
            TransportStream::Tls(stream) => stream.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.stream {
            TransportStream::Plain(stream) => stream.flush(),
            TransportStream::Tls(stream) => stream.flush(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};

    #[test]
    #[ignore = "requires loopback access"]
    fn plain_transport_connects_nonblocking_and_round_trips() {
        let listener =
            TcpListener::bind(("127.0.0.1", 0)).expect("could not bind local test socket");
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0; 4];
            stream.read_exact(&mut buffer).unwrap();
            stream.write_all(&buffer).unwrap();
        });
        let mut transport = Transport::connect(
            "127.0.0.1",
            address.port(),
            Security::Plain,
            Duration::from_secs(2),
        )
        .unwrap();
        transport.write_all(b"ping").unwrap();
        let mut response = [0; 4];
        let mut received = 0;
        for _ in 0..100 {
            match transport.read(&mut response[received..]) {
                Ok(amount) => {
                    if amount == 0 {
                        std::thread::sleep(Duration::from_millis(1));
                    } else {
                        received += amount;
                        if received == response.len() {
                            break;
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(1))
                }
                Err(error) => panic!("unexpected read error: {error}"),
            }
        }
        assert_eq!(received, response.len());
        assert_eq!(&response, b"ping");
        assert!(!transport.is_tls());
        server.join().unwrap();
    }

    #[test]
    #[ignore = "requires loopback access"]
    fn tls_rejects_a_non_tls_peer() {
        let listener =
            TcpListener::bind(("127.0.0.1", 0)).expect("could not bind local test socket");
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(b"this is not TLS").unwrap();
        });
        let error = Transport::connect(
            "127.0.0.1",
            address.port(),
            Security::Tls,
            Duration::from_secs(2),
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("TLS connection failed")
                || error.kind() == io::ErrorKind::Other
        );
        server.join().unwrap();
    }

    #[test]
    fn empty_host_and_zero_port_are_rejected_before_dns() {
        assert_eq!(
            Transport::connect("", 4000, Security::Plain, Duration::from_secs(1))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            Transport::connect("localhost", 0, Security::Plain, Duration::from_secs(1))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }
}
