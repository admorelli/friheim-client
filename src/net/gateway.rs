//! Friheim TLS gateway transport: the only game-facing route in
//! production. The launcher passes the gateway endpoints, the pinned
//! certificate hash(es) and the selected realm by environment
//! (`FRIHEIM_GATEWAY_LOGIN`/`_CHAR`/`_MAP`, `FRIHEIM_GATEWAY_PIN`,
//! `FRIHEIM_REALM`); login presents the single-use game ticket inside
//! TLS and receives a short-lived route ticket, which char and map
//! present instead. Advertised char/map backend addresses are ignored
//! in gateway mode. With none of those variables set, connections stay
//! plaintext exactly as before (local development only); a partial or
//! invalid gateway configuration fails closed, never downgrades.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, Error, SignatureScheme, StreamOwned};
use sha2::{Digest, Sha256};

/// Which gateway port a connection goes to; the port supplies the
/// channel, so the AUTH frame carries only realm and credential.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Channel {
    Login,
    Char,
    Map,
}

/// How long the reader side of a gateway stream waits on the socket
/// before releasing the shared lock, so the writer side (the game
/// thread) is never starved by a blocking TLS read. Sends therefore
/// wait at most this long behind an idle reader.
const GATEWAY_POLL: Duration = Duration::from_millis(5);
/// Handshake + AUTH reply budget; the game packet exchange after that
/// keeps its own timeouts (login sets 20 s, char/map none).
const GATEWAY_AUTH_TIMEOUT: Duration = Duration::from_secs(15);

type TlsStream = StreamOwned<ClientConnection, TcpStream>;

/// A game connection: plaintext TCP (local development) or the pinned
/// TLS gateway stream. Both halves are cloneable for the reader
/// thread; the gateway half shares one rustls connection behind a
/// mutex, with the socket read timeout above acting as the poll.
pub(crate) enum NetStream {
    Plain(TcpStream),
    Gateway(GatewayStream),
}

#[derive(Clone)]
pub(crate) struct GatewayStream {
    inner: Arc<Mutex<TlsStream>>,
    /// Caller-visible read timeout (login's 20 s); the socket itself
    /// polls at `GATEWAY_POLL` underneath.
    read_timeout: Option<Duration>,
}

impl NetStream {
    pub(crate) fn try_clone(&self) -> io::Result<Self> {
        Ok(match self {
            Self::Plain(stream) => Self::Plain(stream.try_clone()?),
            Self::Gateway(stream) => Self::Gateway(stream.clone()),
        })
    }

    pub(crate) fn set_nodelay(&self, nodelay: bool) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.set_nodelay(nodelay),
            Self::Gateway(stream) => stream.inner.lock().unwrap().sock.set_nodelay(nodelay),
        }
    }

    #[cfg(test)]
    pub(crate) fn nodelay(&self) -> io::Result<bool> {
        match self {
            Self::Plain(stream) => stream.nodelay(),
            Self::Gateway(stream) => stream.inner.lock().unwrap().sock.nodelay(),
        }
    }

    pub(crate) fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.set_read_timeout(timeout),
            Self::Gateway(stream) => {
                stream.read_timeout = timeout;
                Ok(())
            }
        }
    }

    pub(crate) fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.shutdown(how),
            Self::Gateway(stream) => stream.inner.lock().unwrap().sock.shutdown(how),
        }
    }
}

impl Read for NetStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            Self::Gateway(stream) => {
                let deadline = stream.read_timeout.map(|timeout| Instant::now() + timeout);
                loop {
                    {
                        let mut inner = stream.inner.lock().unwrap();
                        match inner.read(buf) {
                            Ok(read) => return Ok(read),
                            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                            Err(error) => return Err(error),
                        }
                    }
                    // The socket already waited out GATEWAY_POLL; yield
                    // briefly so a waiting writer takes the lock first.
                    if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                        return Err(io::Error::new(io::ErrorKind::TimedOut, "gateway read timed out"));
                    }
                    std::thread::sleep(Duration::from_micros(200));
                }
            }
        }
    }
}

impl Write for NetStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(buf),
            Self::Gateway(stream) => stream.inner.lock().unwrap().write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Gateway(stream) => stream.inner.lock().unwrap().flush(),
        }
    }
}

/// Verifier that trusts exactly the pinned certificate SHA-256 hashes
/// (current + next during rotation, comma-separated in
/// `FRIHEIM_GATEWAY_PIN`). No CA, no hostname trust, no downgrade;
/// TLS 1.3 signatures are verified with ring as usual.
#[derive(Debug)]
struct PinVerifier {
    pins: Vec<[u8; 32]>,
    provider: Arc<CryptoProvider>,
}

/// The ring provider, chosen deliberately: it is the gateway staging
/// client's provider and needs no post-quantum key exchange.
#[allow(deprecated)]
fn ring_provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let hash: [u8; 32] = Sha256::digest(end_entity.as_ref()).into();
        if self.pins.contains(&hash) { Ok(ServerCertVerified::assertion()) } else { Err(Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer)) }
    }

    fn verify_tls12_signature(&self, _message: &[u8], _cert: &CertificateDer<'_>, _dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::PeerIncompatible(rustls::PeerIncompatible::Tls12NotOffered))
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// The gateway route from the environment: three endpoints, the pin
/// list and the realm the AUTH frame names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GatewayConfig {
    login: String,
    char: String,
    map: String,
    pins: Vec<[u8; 32]>,
    realm: String,
}

const ENV_KEYS: [&str; 5] = ["FRIHEIM_GATEWAY_LOGIN", "FRIHEIM_GATEWAY_CHAR", "FRIHEIM_GATEWAY_MAP", "FRIHEIM_GATEWAY_PIN", "FRIHEIM_REALM"];
const REALMS: [&str; 3] = ["pure", "swift", "storm"];

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

/// Parses the gateway environment. `None` when no `FRIHEIM_GATEWAY_*`
/// variable is set (plaintext development mode; the launcher always
/// passes `FRIHEIM_REALM`, so the realm alone must not trigger
/// gateway mode); `Some(Err(..))` when gateway variables are set but
/// the set is incomplete or invalid, so a misconfigured launcher
/// fails closed instead of silently going plaintext.
fn parse_gateway_config(get: impl Fn(&str) -> Option<String>) -> Option<io::Result<GatewayConfig>> {
    let values: Vec<Option<String>> = ENV_KEYS.iter().map(|key| get(key).map(|value| value.trim().to_owned()).filter(|value| !value.is_empty())).collect();
    // ENV_KEYS[4] is FRIHEIM_REALM: required in gateway mode, but on
    // its own it is just the launcher naming the selected realm.
    if values[..4].iter().all(Option::is_none) {
        return None;
    }
    Some((|| {
        let mut values = values.into_iter();
        let mut take =
            |key: &str| values.next().flatten().ok_or_else(|| invalid(format!("{key} is not set; gateway mode needs all of {}", ENV_KEYS.join(", "))));
        let login = take(ENV_KEYS[0])?;
        let char = take(ENV_KEYS[1])?;
        let map = take(ENV_KEYS[2])?;
        let pin = take(ENV_KEYS[3])?;
        let realm = take(ENV_KEYS[4])?;
        for (key, endpoint) in [(ENV_KEYS[0], &login), (ENV_KEYS[1], &char), (ENV_KEYS[2], &map)] {
            validate_endpoint(endpoint).map_err(|error| invalid(format!("{key}: {error}")))?;
        }
        let pins = parse_pins(&pin)?;
        if !REALMS.contains(&realm.as_str()) {
            return Err(invalid(format!("FRIHEIM_REALM must be one of {}, got {realm:?}", REALMS.join("/"))));
        }
        Ok(GatewayConfig { login, char, map, pins, realm })
    })())
}

fn validate_endpoint(endpoint: &str) -> io::Result<()> {
    let Some((host, port)) = endpoint.rsplit_once(':') else {
        return Err(invalid(format!("gateway endpoint {endpoint:?} is not host:port")));
    };
    if host.is_empty() || host.chars().any(char::is_whitespace) || port.parse::<u16>().map_or(true, |port| port == 0) {
        return Err(invalid(format!("gateway endpoint {endpoint:?} is not host:port")));
    }
    Ok(())
}

/// `FRIHEIM_GATEWAY_PIN`: SHA-256 hex of the gateway certificate DER,
/// comma-separated while a rotation carries current + next.
fn parse_pins(text: &str) -> io::Result<Vec<[u8; 32]>> {
    text.split(',')
        .map(|pin| {
            let pin = pin.trim();
            if pin.len() != 64 || !pin.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(invalid("FRIHEIM_GATEWAY_PIN entries must be 64 hex characters (SHA-256 of the certificate DER)"));
            }
            let mut bytes = [0u8; 32];
            for (index, byte) in bytes.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&pin[index * 2..index * 2 + 2], 16).map_err(|_| invalid("bad FRIHEIM_GATEWAY_PIN hex"))?;
            }
            Ok(bytes)
        })
        .collect()
}

/// The route ticket login received, kept in memory only for the char
/// and map AUTH frames. Never written to disk or logged.
static ROUTE_TICKET: Mutex<Option<String>> = Mutex::new(None);

fn store_route_ticket(ticket: String) {
    *ROUTE_TICKET.lock().unwrap() = Some(ticket);
}

fn route_ticket() -> io::Result<String> {
    ROUTE_TICKET
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "gateway mode: no route ticket yet; sign in through the launcher first"))
}

/// Opens one game connection. Without gateway variables this is the
/// plaintext `plain` connect, unchanged. In gateway mode the
/// advertised backend address behind `plain` is never dialled: login
/// presents the game `credential` (the launcher ticket) and stores
/// the route ticket it gets back; char and map present that route
/// ticket. A password login has no credential and is refused here.
pub(crate) fn open(channel: Channel, credential: Option<&str>, plain: impl FnOnce() -> io::Result<TcpStream>) -> io::Result<NetStream> {
    let Some(config) = parse_gateway_config(|key| std::env::var(key).ok()) else {
        return Ok(NetStream::Plain(plain()?));
    };
    let config = config?;
    let credential = match channel {
        Channel::Login => credential
            .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "gateway mode requires the launcher ticket; password login cannot use it"))?
            .to_owned(),
        Channel::Char | Channel::Map => route_ticket()?,
    };
    let (stream, ticket) = config.connect(channel, &credential)?;
    if channel == Channel::Login {
        let ticket = ticket.ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "gateway login reply carried no route ticket"))?;
        store_route_ticket(ticket);
    }
    Ok(NetStream::Gateway(stream))
}

impl GatewayConfig {
    fn endpoint(&self, channel: Channel) -> &str {
        match channel {
            Channel::Login => &self.login,
            Channel::Char => &self.char,
            Channel::Map => &self.map,
        }
    }

    /// TLS to the channel's gateway port, AUTH inside it, then the
    /// spliced stream plus the route ticket (login only).
    fn connect(&self, channel: Channel, credential: &str) -> io::Result<(GatewayStream, Option<String>)> {
        if credential.is_empty() || credential.chars().any(char::is_whitespace) {
            return Err(invalid("gateway credential is empty or contains whitespace"));
        }
        let endpoint = self.endpoint(channel);
        let provider = ring_provider();
        let mut config = ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|error| invalid(error.to_string()))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(PinVerifier { pins: self.pins.clone(), provider }))
            .with_no_client_auth();
        config.alpn_protocols = vec![b"friheim-gw/1".to_vec()];
        // The pin is the trust anchor, not the name; SNI carries the
        // endpoint host when it is a DNS name, a placeholder otherwise.
        let host = endpoint.rsplit_once(':').map(|(host, _)| host.trim_matches(['[', ']'])).unwrap_or(endpoint);
        let server_name = ServerName::try_from(host.to_owned()).unwrap_or_else(|_| ServerName::try_from("gateway.friheim.invalid").unwrap());
        let connection = ClientConnection::new(Arc::new(config), server_name).map_err(|error| invalid(error.to_string()))?;

        let mut last_error = None;
        let mut socket = None;
        for address in endpoint.to_socket_addrs()? {
            match TcpStream::connect_timeout(&address, super::CONNECT_TIMEOUT) {
                Ok(stream) => {
                    socket = Some(stream);
                    break;
                }
                Err(error) => last_error = Some(error),
            }
        }
        let socket = socket.ok_or_else(|| last_error.unwrap_or_else(|| invalid(format!("gateway endpoint {endpoint:?} did not resolve"))))?;
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(GATEWAY_AUTH_TIMEOUT))?;
        socket.set_write_timeout(Some(GATEWAY_AUTH_TIMEOUT))?;

        let mut stream = StreamOwned::new(connection, socket);
        stream.write_all(format!("AUTH {} {credential}\n", self.realm).as_bytes())?;
        // Byte at a time: game bytes the backend sends right after the
        // reply stay buffered in rustls, never over-read and lost.
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        while !line.ends_with(b"\n") && line.len() < 512 {
            if stream.read(&mut byte)? == 0 {
                break;
            }
            line.push(byte[0]);
        }
        let ticket = parse_auth_reply(&String::from_utf8_lossy(&line), channel)?;
        // From here the reader/writer share the stream by polling.
        stream.sock.set_read_timeout(Some(GATEWAY_POLL))?;
        stream.sock.set_write_timeout(None)?;
        Ok((GatewayStream { inner: Arc::new(Mutex::new(stream)), read_timeout: None }, ticket))
    }
}

/// `OK <route-ticket>` on login, `OK` on char/map; anything else is a
/// refusal whose text is safe to show (it never echoes the credential).
fn parse_auth_reply(line: &str, channel: Channel) -> io::Result<Option<String>> {
    let reply = line.trim();
    if let Some(ticket) = reply.strip_prefix("OK ") {
        let ticket = ticket.trim();
        if ticket.is_empty() || ticket.chars().any(char::is_whitespace) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "gateway sent a malformed route ticket"));
        }
        return Ok(Some(ticket.to_owned()));
    }
    if reply == "OK" {
        if channel == Channel::Login {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "gateway login reply carried no route ticket"));
        }
        return Ok(None);
    }
    let shown: String = reply.chars().take(120).collect();
    Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("gateway rejected sign-in: {shown}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn config_from(pairs: &[(&str, &str)]) -> Option<io::Result<GatewayConfig>> {
        let map: HashMap<&str, &str> = pairs.iter().copied().collect();
        parse_gateway_config(|key| map.get(key).map(|value| value.to_string()))
    }

    const PIN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn no_gateway_env_means_plaintext_development() {
        assert!(config_from(&[]).is_none());
        assert!(config_from(&[("FRIHEIM_REALM", "  ")]).is_none());
        // The launcher always passes the realm, gateway or not.
        assert!(config_from(&[("FRIHEIM_REALM", "pure")]).is_none());
    }

    #[test]
    fn a_partial_gateway_env_fails_closed() {
        let error = config_from(&[("FRIHEIM_GATEWAY_LOGIN", "127.0.0.1:16901")]).unwrap().unwrap_err();
        assert!(error.to_string().contains("FRIHEIM_GATEWAY_CHAR"), "{error}");
    }

    #[test]
    fn parses_endpoints_pins_and_realm() {
        let config = config_from(&[
            ("FRIHEIM_GATEWAY_LOGIN", "gateway.example:16901"),
            ("FRIHEIM_GATEWAY_CHAR", "gateway.example:16902"),
            ("FRIHEIM_GATEWAY_MAP", "gateway.example:16903"),
            ("FRIHEIM_GATEWAY_PIN", &format!("{PIN}, {}", PIN.to_uppercase())),
            ("FRIHEIM_REALM", "swift"),
        ])
        .unwrap()
        .unwrap();
        assert_eq!(config.endpoint(Channel::Login), "gateway.example:16901");
        assert_eq!(config.endpoint(Channel::Char), "gateway.example:16902");
        assert_eq!(config.endpoint(Channel::Map), "gateway.example:16903");
        assert_eq!(config.pins.len(), 2, "current + next pin during rotation");
        assert_eq!(config.pins[0], config.pins[1]);
        assert_eq!(config.realm, "swift");
    }

    #[test]
    fn rejects_a_bad_pin_realm_or_endpoint() {
        let base = [
            ("FRIHEIM_GATEWAY_LOGIN", "127.0.0.1:16901"),
            ("FRIHEIM_GATEWAY_CHAR", "127.0.0.1:16902"),
            ("FRIHEIM_GATEWAY_MAP", "127.0.0.1:16903"),
            ("FRIHEIM_GATEWAY_PIN", PIN),
            ("FRIHEIM_REALM", "pure"),
        ];
        for (key, value) in [("FRIHEIM_GATEWAY_PIN", "abcd"), ("FRIHEIM_REALM", "eden"), ("FRIHEIM_GATEWAY_MAP", "no-port"), ("FRIHEIM_GATEWAY_MAP", "host:0")]
        {
            let pairs: Vec<(&str, &str)> = base.iter().map(|(k, v)| if *k == key { (*k, value) } else { (*k, *v) }).collect();
            assert!(config_from(&pairs).unwrap().is_err(), "{key}={value} must be refused");
        }
    }

    #[test]
    fn reads_the_auth_reply() {
        assert_eq!(parse_auth_reply("OK route-ticket-1\n", Channel::Login).unwrap().as_deref(), Some("route-ticket-1"));
        assert_eq!(parse_auth_reply("OK\n", Channel::Char).unwrap(), None);
        assert_eq!(parse_auth_reply("OK\n", Channel::Map).unwrap(), None);
        assert!(parse_auth_reply("OK\n", Channel::Login).is_err(), "login needs the route ticket");
        assert!(parse_auth_reply("ERR bad ticket\n", Channel::Login).is_err());
        assert!(parse_auth_reply("", Channel::Char).is_err());
        assert!(parse_auth_reply("OK two words\n", Channel::Login).is_err());
    }

    #[test]
    fn the_pin_verifier_trusts_only_the_pinned_certificate() {
        let certificate = CertificateDer::from(vec![1u8, 2, 3, 4]);
        let pin: [u8; 32] = Sha256::digest(certificate.as_ref()).into();
        let name = ServerName::try_from("gateway.friheim.invalid").unwrap();
        let pinned = PinVerifier { pins: vec![pin], provider: ring_provider() };
        assert!(pinned.verify_server_cert(&certificate, &[], &name, &[], UnixTime::now()).is_ok());
        let other = PinVerifier { pins: vec![[0u8; 32]], provider: ring_provider() };
        assert!(other.verify_server_cert(&certificate, &[], &name, &[], UnixTime::now()).is_err());
    }
}
