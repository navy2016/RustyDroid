//! Bounded host TCP sockets for Java's basic Socket APIs, including TLS clients.

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

use crate::engine::Engine;
use crate::err::{not_implemented, Throwable, VmExit};
use crate::heap::{ElemKind, ObjRef};
use crate::value::Value;

pub(crate) const SOCKET_FACTORY: &str = "Ljavax/net/SocketFactory;";
pub(crate) const SSL_SOCKET_FACTORY: &str = "Ljavax/net/ssl/SSLSocketFactory;";
const SSL_CONTEXT: &str = "Ljavax/net/ssl/SSLContext;";
const SOCKET: &str = "Ljava/net/Socket;";
const SSL_SOCKET: &str = "Ljavax/net/ssl/SSLSocket;";
const SSL_SESSION: &str = "Ljavax/net/ssl/SSLSession;";
const INET_ADDRESS: &str = "Ljava/net/InetAddress;";
const INET_SOCKET_ADDRESS: &str = "Ljava/net/InetSocketAddress;";
const INPUT_STREAM: &str = "Ljava/io/InputStream;";
const OUTPUT_STREAM: &str = "Ljava/io/OutputStream;";
const INTERNET: &str = "android.permission.INTERNET";
const ACCESS_LOCAL_NETWORK: &str = "android.permission.ACCESS_LOCAL_NETWORK";
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_READ_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_HOST_BYTES: usize = 253;
const MAX_OPEN_SOCKETS: usize = 128;
const MAX_RESOLVED_ADDRESSES: usize = 16;
const MAX_DNS_WORKERS: usize = 8;
const DNS_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_READ_BYTES: usize = 1024 * 1024;
const MAX_WRITE_BYTES: usize = 1024 * 1024;
const MAX_WRITE_CHUNK: usize = 16 * 1024;
static ACTIVE_DNS_WORKERS: AtomicUsize = AtomicUsize::new(0);
type TlsStream = StreamOwned<ClientConnection, TcpStream>;

pub(crate) mod security;

#[cfg(test)]
std::thread_local! {
    static TEST_TLS_ROOTS: std::cell::RefCell<Option<RootCertStore>> = const { std::cell::RefCell::new(None) };
}

struct DnsWorkerPermit;

impl Drop for DnsWorkerPermit {
    fn drop(&mut self) {
        ACTIVE_DNS_WORKERS.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(crate) struct TcpSocketState {
    stream: Option<TcpStream>,
    tls_stream: Option<TlsStream>,
    connected: bool,
    closed: bool,
    input_shutdown: bool,
    output_shutdown: bool,
    read_timeout: Duration,
    reported_read_timeout_ms: i32,
    host: Option<String>,
    port: Option<u16>,
}

impl TcpSocketState {
    fn new() -> Self {
        Self {
            stream: None,
            tls_stream: None,
            connected: false,
            closed: false,
            input_shutdown: false,
            output_shutdown: false,
            read_timeout: MAX_READ_TIMEOUT,
            reported_read_timeout_ms: 0,
            host: None,
            port: None,
        }
    }
}

fn tls_exception(message: impl Into<String>) -> VmExit {
    exception("Ljavax/net/ssl/SSLHandshakeException;", message)
}

fn exception(class: &str, message: impl Into<String>) -> VmExit {
    Throwable::new(class, message).into()
}

fn illegal_argument(message: impl Into<String>) -> VmExit {
    exception("Ljava/lang/IllegalArgumentException;", message)
}

fn socket_exception(message: impl Into<String>) -> VmExit {
    exception("Ljava/net/SocketException;", message)
}

fn local_network_timeout() -> VmExit {
    exception(
        "Ljava/net/SocketTimeoutException;",
        "local network traffic blocked by ACCESS_LOCAL_NETWORK",
    )
}

fn tls_client_config(vm: &Engine, host: &str) -> Result<Arc<ClientConfig>, VmExit> {
    let roots = if let Some(roots) = security::tls_roots(vm, host)? {
        roots
    } else {
        #[cfg(test)]
        if let Some(roots) = TEST_TLS_ROOTS.with_borrow(Clone::clone) {
            roots
        } else {
            RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned())
        }
        #[cfg(not(test))]
        {
            RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned())
        }
    };
    Ok(Arc::new(
        ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    ))
}

#[cfg(test)]
pub(crate) fn set_test_tls_roots(roots: RootCertStore) {
    TEST_TLS_ROOTS.set(Some(roots));
}

fn io_exception(error: std::io::Error) -> VmExit {
    let class = if matches!(
        error.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ) {
        "Ljava/net/SocketTimeoutException;"
    } else {
        "Ljava/io/IOException;"
    };
    exception(class, error.to_string())
}

fn arg_obj(args: &[Value], index: usize) -> Option<ObjRef> {
    args.get(index)
        .and_then(|value| value.as_ref().ok().flatten())
}

fn arg_string(vm: &Engine, args: &[Value], index: usize) -> Result<String, VmExit> {
    let Some(object) = arg_obj(args, index) else {
        return Err(exception(
            "Ljava/lang/NullPointerException;",
            "host is null",
        ));
    };
    vm.heap
        .as_str(object)
        .map(str::to_string)
        .map_err(|_| illegal_argument("host must be a String"))
}

fn arg_int(args: &[Value], index: usize) -> Result<i32, VmExit> {
    args.get(index)
        .ok_or_else(|| illegal_argument("missing integer argument"))?
        .as_int()
        .map_err(|error| illegal_argument(error.to_string()))
}

fn granted(vm: &Engine, permission: &str) -> bool {
    vm.granted_permissions
        .as_ref()
        .is_none_or(|permissions| permissions.contains(permission))
}

fn require_internet(vm: &Engine) -> Result<(), VmExit> {
    if granted(vm, INTERNET) {
        Ok(())
    } else {
        Err(socket_exception(format!("Permission denied: {INTERNET}")))
    }
}

fn is_local_network_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            if ip.is_loopback() {
                return false;
            }
            let [a, b, _, _] = ip.octets();
            ip.is_private()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_broadcast()
                || ip.is_unspecified()
                || (a == 100 && (64..=127).contains(&b))
        }
        IpAddr::V6(ip) => {
            if ip.is_loopback() {
                return false;
            }
            if let Some(v4) = ip.to_ipv4_mapped() {
                return is_local_network_address(IpAddr::V4(v4));
            }
            let first = ip.segments()[0];
            (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || (first & 0xffc0) == 0xfec0
                || ip.is_multicast()
                || ip.is_unspecified()
        }
    }
}

fn permitted_addresses(
    vm: &Engine,
    host: &str,
    addresses: Vec<SocketAddr>,
) -> Result<Vec<SocketAddr>, VmExit> {
    if vm.runtime_sdk < 37 || vm.target_sdk < 37 || granted(vm, ACCESS_LOCAL_NETWORK) {
        return Ok(addresses);
    }
    let local_name = host
        .trim_end_matches('.')
        .to_ascii_lowercase()
        .ends_with(".local");
    if local_name {
        return Err(local_network_timeout());
    }
    let public_addresses: Vec<_> = addresses
        .into_iter()
        .filter(|address| !is_local_network_address(address.ip()))
        .collect();
    if public_addresses.is_empty() {
        return Err(local_network_timeout());
    }
    Ok(public_addresses)
}

pub(crate) fn check_socket_access(vm: &Engine, host: &str, peer: SocketAddr) -> Result<(), VmExit> {
    require_internet(vm)?;
    permitted_addresses(vm, host, vec![peer]).map(|_| ())
}

fn ensure_socket_access(vm: &Engine, socket: ObjRef) -> Result<(), VmExit> {
    let state = socket_state(vm, socket)?;
    let peer = if let Some(stream) = &state.stream {
        stream.peer_addr().map_err(io_exception)?
    } else if let Some(stream) = &state.tls_stream {
        stream.get_ref().peer_addr().map_err(io_exception)?
    } else {
        return Err(socket_exception("Socket is not connected"));
    };
    check_socket_access(vm, state.host.as_deref().unwrap_or(""), peer)
}

fn socket_read(vm: &mut Engine, socket: ObjRef, bytes: &mut [u8]) -> Result<usize, VmExit> {
    ensure_socket_access(vm, socket)?;
    let state = socket_state_mut(vm, socket)?;
    if let Some(stream) = &mut state.tls_stream {
        stream.read(bytes).map_err(io_exception)
    } else {
        state
            .stream
            .as_mut()
            .ok_or_else(|| socket_exception("Socket is not connected"))?
            .read(bytes)
            .map_err(io_exception)
    }
}

fn socket_write_all(vm: &mut Engine, socket: ObjRef, bytes: &[u8]) -> Result<(), VmExit> {
    ensure_socket_access(vm, socket)?;
    let state = socket_state_mut(vm, socket)?;
    if let Some(stream) = &mut state.tls_stream {
        stream.write_all(bytes).map_err(io_exception)
    } else {
        state
            .stream
            .as_mut()
            .ok_or_else(|| socket_exception("Socket is not connected"))?
            .write_all(bytes)
            .map_err(io_exception)
    }
}

fn socket_flush(vm: &mut Engine, socket: ObjRef) -> Result<(), VmExit> {
    ensure_socket_access(vm, socket)?;
    let state = socket_state_mut(vm, socket)?;
    if let Some(stream) = &mut state.tls_stream {
        stream.flush().map_err(io_exception)
    } else {
        Ok(())
    }
}

fn socket_set_nodelay(vm: &mut Engine, socket: ObjRef, enabled: bool) -> Result<(), VmExit> {
    let state = socket_state_mut(vm, socket)?;
    let stream = if let Some(stream) = &mut state.tls_stream {
        &mut stream.sock
    } else {
        state
            .stream
            .as_mut()
            .ok_or_else(|| socket_exception("Socket is not connected"))?
    };
    stream
        .set_nodelay(enabled)
        .map_err(|error| exception("Ljava/net/SocketException;", error.to_string()))
}

fn socket_shutdown(
    vm: &mut Engine,
    socket: ObjRef,
    direction: std::net::Shutdown,
) -> Result<(), VmExit> {
    let state = socket_state_mut(vm, socket)?;
    let stream = if let Some(stream) = &mut state.tls_stream {
        &mut stream.sock
    } else {
        state
            .stream
            .as_mut()
            .ok_or_else(|| socket_exception("Socket is not connected"))?
    };
    stream
        .shutdown(direction)
        .map_err(|error| exception("Ljava/net/SocketException;", error.to_string()))
}

fn register_socket(vm: &mut Engine, socket: ObjRef) -> Result<(), VmExit> {
    if vm.tcp_sockets.contains_key(&socket) {
        return Ok(());
    }
    if vm
        .tcp_sockets
        .values()
        .filter(|state| !state.closed)
        .count()
        >= MAX_OPEN_SOCKETS
    {
        return Err(socket_exception("Socket descriptor limit exceeded"));
    }
    vm.tcp_sockets.insert(socket, TcpSocketState::new());
    Ok(())
}

fn create_socket_with_class(vm: &mut Engine, class: &str) -> Result<ObjRef, VmExit> {
    let socket = vm.heap.alloc_instance(class.to_string(), Vec::new())?;
    register_socket(vm, socket)?;
    Ok(socket)
}

fn create_socket(vm: &mut Engine) -> Result<ObjRef, VmExit> {
    create_socket_with_class(vm, SOCKET)
}

fn create_connected_socket(vm: &mut Engine, host: &str, port: i32) -> Result<ObjRef, VmExit> {
    let socket = create_socket(vm)?;
    if let Err(error) = connect_socket(vm, socket, host, host, port, DEFAULT_CONNECT_TIMEOUT, false)
    {
        vm.tcp_sockets.remove(&socket);
        return Err(error);
    }
    Ok(socket)
}

fn create_connected_tls_socket(
    vm: &mut Engine,
    connect_host: &str,
    tls_host: &str,
    port: i32,
) -> Result<ObjRef, VmExit> {
    let socket = create_socket_with_class(vm, SSL_SOCKET)?;
    if let Err(error) = connect_socket(
        vm,
        socket,
        connect_host,
        tls_host,
        port,
        DEFAULT_CONNECT_TIMEOUT,
        true,
    ) {
        vm.tcp_sockets.remove(&socket);
        return Err(error);
    }
    Ok(socket)
}

fn resolve_addresses(host: &str, port: u16) -> Result<Vec<SocketAddr>, VmExit> {
    resolve_addresses_with_timeout(host, port, DNS_TIMEOUT)
}

fn resolve_addresses_with_timeout(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<Vec<SocketAddr>, VmExit> {
    if let Ok(address) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(address, port)]);
    }
    let mut active = ACTIVE_DNS_WORKERS.load(Ordering::Acquire);
    loop {
        if active >= MAX_DNS_WORKERS {
            return Err(socket_exception("DNS worker limit exceeded"));
        }
        match ACTIVE_DNS_WORKERS.compare_exchange_weak(
            active,
            active + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => break,
            Err(current) => active = current,
        }
    }
    let permit = DnsWorkerPermit;
    let lookup_host = host.to_string();
    let (sender, receiver) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("rd-vm-dns".to_string())
        .spawn(move || {
            let _permit = permit;
            let addresses = (lookup_host.as_str(), port)
                .to_socket_addrs()
                .map(|resolved| resolved.take(MAX_RESOLVED_ADDRESSES).collect::<Vec<_>>());
            let _ = sender.send(addresses);
        })
        .map_err(|error| socket_exception(format!("DNS worker spawn failed: {error}")))?;
    match receiver.recv_timeout(timeout.min(DNS_TIMEOUT)) {
        Ok(Ok(addresses)) if !addresses.is_empty() => Ok(addresses),
        Ok(Ok(_)) => Err(exception(
            "Ljava/net/UnknownHostException;",
            format!("no addresses for {host}"),
        )),
        Ok(Err(error)) => Err(exception(
            "Ljava/net/UnknownHostException;",
            error.to_string(),
        )),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(exception(
            "Ljava/net/SocketTimeoutException;",
            format!("DNS lookup timed out for {host}"),
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(socket_exception("DNS worker stopped")),
    }
}

pub(crate) struct DeadlineTcp {
    stream: TcpStream,
    deadline: Instant,
    timeout: Duration,
}

impl DeadlineTcp {
    fn remaining(&self) -> std::io::Result<Duration> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            Err(std::io::ErrorKind::TimedOut.into())
        } else {
            Ok(remaining.min(self.timeout))
        }
    }
}

impl Read for DeadlineTcp {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        self.stream.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(bytes)
    }
}

impl Write for DeadlineTcp {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.remaining()?;
        self.stream.flush()
    }
}

pub(crate) enum HttpTransport {
    Plain(DeadlineTcp),
    Tls(Box<StreamOwned<ClientConnection, DeadlineTcp>>),
}

impl Read for HttpTransport {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(bytes),
            Self::Tls(stream) => {
                stream.sock.remaining()?;
                stream.read(bytes)
            }
        }
    }
}

impl Write for HttpTransport {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(bytes),
            Self::Tls(stream) => {
                stream.sock.remaining()?;
                stream.write(bytes)
            }
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Tls(stream) => {
                stream.sock.remaining()?;
                stream.flush()
            }
        }
    }
}

pub(crate) fn open_http_transport(
    vm: &Engine,
    host: &str,
    port: u16,
    tls: bool,
    connect_timeout: Duration,
    read_timeout: Duration,
    deadline: Instant,
) -> Result<(HttpTransport, SocketAddr), VmExit> {
    require_internet(vm)?;
    let tls_config = if tls {
        Some(tls_client_config(vm, host)?)
    } else {
        if !security::cleartext_permitted(vm, Some(host))? {
            return Err(exception(
                "Ljava/io/IOException;",
                "cleartext HTTP denied by application network security policy",
            ));
        }
        None
    };
    if vm.runtime_sdk >= 37
        && vm.target_sdk >= 37
        && !granted(vm, ACCESS_LOCAL_NETWORK)
        && host
            .trim_end_matches('.')
            .to_ascii_lowercase()
            .ends_with(".local")
    {
        return Err(local_network_timeout());
    }
    let connect_deadline = (Instant::now() + connect_timeout).min(deadline);
    if connect_deadline <= Instant::now() {
        return Err(io_exception(std::io::ErrorKind::TimedOut.into()));
    }
    let addresses = resolve_addresses_with_timeout(
        host,
        port,
        connect_deadline.saturating_duration_since(Instant::now()),
    )?;
    let addresses = permitted_addresses(vm, host, addresses)?;
    let mut last_error = std::io::Error::from(std::io::ErrorKind::TimedOut);
    for address in addresses {
        let remaining = connect_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io_exception(std::io::ErrorKind::TimedOut.into()));
        }
        let stream = match TcpStream::connect_timeout(&address, remaining) {
            Ok(stream) => stream,
            Err(error) => {
                last_error = error;
                continue;
            }
        };
        let stream = DeadlineTcp {
            stream,
            deadline: connect_deadline,
            timeout: read_timeout,
        };
        let transport = if let Some(config) = &tls_config {
            let server_name = ServerName::try_from(host.to_string())
                .map_err(|error| tls_exception(error.to_string()))?;
            let connection = ClientConnection::new(Arc::clone(config), server_name)
                .map_err(|error| tls_exception(error.to_string()))?;
            let mut tls = StreamOwned::new(connection, stream);
            while tls.conn.is_handshaking() {
                tls.conn.complete_io(&mut tls.sock).map_err(|error| {
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) {
                        io_exception(error)
                    } else {
                        tls_exception(error.to_string())
                    }
                })?;
            }
            tls.sock.deadline = deadline;
            HttpTransport::Tls(Box::new(tls))
        } else {
            HttpTransport::Plain(DeadlineTcp { deadline, ..stream })
        };
        return Ok((transport, address));
    }
    if Instant::now() >= connect_deadline {
        return Err(io_exception(std::io::ErrorKind::TimedOut.into()));
    }
    if matches!(
        last_error.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ) {
        return Err(io_exception(last_error));
    }
    Err(exception(
        "Ljava/net/ConnectException;",
        last_error.to_string(),
    ))
}

fn connect_socket(
    vm: &mut Engine,
    socket: ObjRef,
    connect_host: &str,
    tls_host: &str,
    port: i32,
    timeout: Duration,
    tls: bool,
) -> Result<(), VmExit> {
    require_internet(vm)?;
    if connect_host.is_empty() || connect_host.len() > MAX_HOST_BYTES {
        return Err(exception(
            "Ljava/net/UnknownHostException;",
            format!("invalid host name: {connect_host}"),
        ));
    }
    if !(0..=65535).contains(&port) {
        return Err(illegal_argument(format!("port out of range: {port}")));
    }
    let local_name = connect_host
        .trim_end_matches('.')
        .to_ascii_lowercase()
        .ends_with(".local");
    if vm.runtime_sdk >= 37
        && vm.target_sdk >= 37
        && local_name
        && !granted(vm, ACCESS_LOCAL_NETWORK)
    {
        return Err(local_network_timeout());
    }
    let state = vm
        .tcp_sockets
        .get(&socket)
        .ok_or_else(|| socket_exception("Socket is closed"))?;
    if state.closed {
        return Err(socket_exception("Socket is closed"));
    }
    if state.connected {
        return Err(socket_exception("Socket is already connected"));
    }
    let tls_config = tls.then(|| tls_client_config(vm, tls_host)).transpose()?;
    let addresses = resolve_addresses(connect_host, port as u16)?;
    if addresses.is_empty() {
        return Err(exception(
            "Ljava/net/UnknownHostException;",
            format!("no addresses for {connect_host}"),
        ));
    }
    let addresses = permitted_addresses(vm, connect_host, addresses)?;
    let deadline = std::time::Instant::now() + timeout;

    let mut last_error = None;
    let mut connected = None;
    for address in addresses.into_iter().take(MAX_RESOLVED_ADDRESSES) {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&address, remaining) {
            Ok(stream) => {
                connected = Some(stream);
                break;
            }
            Err(error) => last_error = Some(error),
        }
    }
    let stream = connected.ok_or_else(|| {
        let timed_out = last_error
            .as_ref()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::TimedOut);
        let message = last_error.map_or_else(
            || "connection failed".to_string(),
            |error| error.to_string(),
        );
        let timed_out = timed_out || std::time::Instant::now() >= deadline;
        let class = if timed_out {
            "Ljava/net/SocketTimeoutException;"
        } else {
            "Ljava/net/ConnectException;"
        };
        exception(class, message)
    })?;
    let read_timeout = vm
        .tcp_sockets
        .get(&socket)
        .map_or(DEFAULT_READ_TIMEOUT, |state| state.read_timeout);
    stream
        .set_read_timeout(Some(read_timeout))
        .and_then(|()| stream.set_write_timeout(Some(MAX_READ_TIMEOUT)))
        .map_err(|error| exception("Ljava/net/SocketException;", error.to_string()))?;
    let state = vm
        .tcp_sockets
        .get_mut(&socket)
        .ok_or_else(|| socket_exception("Socket is closed"))?;
    if let Some(config) = tls_config {
        let server_name = ServerName::try_from(tls_host.to_string())
            .map_err(|error| tls_exception(format!("invalid TLS server name: {error}")))?;
        let mut tls_stream = StreamOwned::new(
            ClientConnection::new(config, server_name)
                .map_err(|error| tls_exception(error.to_string()))?,
            stream,
        );
        while tls_stream.conn.is_handshaking() {
            tls_stream
                .conn
                .complete_io(&mut tls_stream.sock)
                .map_err(|error| tls_exception(error.to_string()))?;
        }
        state.tls_stream = Some(tls_stream);
    } else {
        state.stream = Some(stream);
    }
    state.connected = true;
    state.host = Some(connect_host.to_string());
    state.port = Some(port as u16);
    Ok(())
}

fn new_stream_wrapper(vm: &mut Engine, class: &str, socket: ObjRef) -> Result<Value, VmExit> {
    let wrapper = vm.heap.alloc_instance(
        class.to_string(),
        vec![("rd_socket".to_string(), Value::Obj(socket))],
    )?;
    Ok(Value::Obj(wrapper))
}

fn stream_socket(vm: &Engine, wrapper: ObjRef) -> Result<ObjRef, VmExit> {
    match vm.heap.get_field(wrapper, "rd_socket") {
        Ok(Value::Obj(socket)) => Ok(socket),
        _ => Err(socket_exception("Socket stream is closed")),
    }
}

fn timeout_from_millis(
    millis: i32,
    default: Duration,
    maximum: Duration,
) -> Result<Duration, VmExit> {
    if millis < 0 {
        return Err(illegal_argument("timeout value is negative"));
    }
    if millis == 0 {
        return Ok(default);
    }
    Ok(Duration::from_millis(millis as u64).min(maximum))
}

fn socket_state(vm: &Engine, socket: ObjRef) -> Result<&TcpSocketState, VmExit> {
    let state = vm
        .tcp_sockets
        .get(&socket)
        .ok_or_else(|| socket_exception("Socket is closed"))?;
    if state.closed {
        return Err(socket_exception("Socket is closed"));
    }
    Ok(state)
}

fn socket_state_mut(vm: &mut Engine, socket: ObjRef) -> Result<&mut TcpSocketState, VmExit> {
    let state = vm
        .tcp_sockets
        .get_mut(&socket)
        .ok_or_else(|| socket_exception("Socket is closed"))?;
    if state.closed {
        return Err(socket_exception("Socket is closed"));
    }
    Ok(state)
}

fn close_socket(vm: &mut Engine, socket: ObjRef) -> Result<(), VmExit> {
    let state = vm
        .tcp_sockets
        .get_mut(&socket)
        .ok_or_else(|| socket_exception("Socket is closed"))?;
    if !state.closed {
        state.closed = true;
        state.stream.take();
        state.tls_stream.take();
    }
    Ok(())
}

fn inet_address(vm: &mut Engine, host: String, address: String) -> Result<Value, VmExit> {
    let name = crate::intrinsics::alloc_string(vm, host)?;
    let address = crate::intrinsics::alloc_string(vm, address)?;
    let object = vm.heap.alloc_instance(
        INET_ADDRESS.to_string(),
        vec![
            ("rd_host".to_string(), Value::Obj(name)),
            ("rd_address".to_string(), Value::Obj(address)),
        ],
    )?;
    Ok(Value::Obj(object))
}

fn inet_address_host(vm: &Engine, object: ObjRef) -> Result<String, VmExit> {
    let host = match vm.heap.get_field(object, "rd_host") {
        Ok(Value::Obj(host)) => vm.heap.as_str(host).map(str::to_string).ok(),
        _ => None,
    };
    host.ok_or_else(|| exception("Ljava/net/UnknownHostException;", "address has no host"))
}

fn inet_address_literal(vm: &Engine, object: ObjRef) -> Result<String, VmExit> {
    match vm.heap.get_field(object, "rd_address") {
        Ok(Value::Obj(address)) => vm.heap.as_str(address).map(str::to_string).map_err(|_| {
            exception(
                "Ljava/net/UnknownHostException;",
                "address has no IP literal",
            )
        }),
        _ => inet_address_host(vm, object),
    }
}

fn resolve_host(vm: &Engine, host: &str) -> Result<Vec<IpAddr>, VmExit> {
    if host.len() > MAX_HOST_BYTES {
        return Err(exception(
            "Ljava/net/UnknownHostException;",
            "host name is too long",
        ));
    }
    if let Ok(address) = host.parse::<IpAddr>() {
        return Ok(vec![address]);
    }
    require_internet(vm)?;
    if vm.runtime_sdk >= 37
        && vm.target_sdk >= 37
        && host
            .trim_end_matches('.')
            .to_ascii_lowercase()
            .ends_with(".local")
        && !granted(vm, ACCESS_LOCAL_NETWORK)
    {
        return Err(local_network_timeout());
    }
    let addresses = resolve_addresses(host, 0)?
        .into_iter()
        .map(|address| address.ip())
        .collect::<Vec<_>>();
    if addresses.is_empty() {
        return Err(exception(
            "Ljava/net/UnknownHostException;",
            format!("no addresses for {host}"),
        ));
    }
    Ok(addresses)
}

fn inet_address_array(
    vm: &mut Engine,
    host: &str,
    addresses: Vec<IpAddr>,
) -> Result<Value, VmExit> {
    let mut values = Vec::with_capacity(addresses.len());
    for address in addresses {
        values.push(inet_address(vm, host.to_string(), address.to_string())?);
    }
    let array = vm
        .heap
        .alloc_array(ElemKind::Obj, values.len(), INET_ADDRESS)?;
    let elements = vm
        .heap
        .array_elems_mut(array)
        .map_err(|error| VmExit::from(crate::err::vm_error("VM_TYPE_ERROR", error)))?;
    elements.clear();
    elements.extend(values);
    Ok(Value::Obj(array))
}

/// `getDefault()` returns a configured factory; it does not claim TLS support.
pub(crate) fn static_intrinsic(
    vm: &mut Engine,
    class: &str,
    name: &str,
    _sig: &str,
    _args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if class == INET_ADDRESS {
        match (name, _sig) {
            ("getByName", "(Ljava/lang/String;)Ljava/net/InetAddress;") => {
                let host = arg_string(vm, _args, 0)?;
                let address = resolve_host(vm, &host)?.into_iter().next().ok_or_else(|| {
                    exception("Ljava/net/UnknownHostException;", "host has no addresses")
                })?;
                return Ok(Some(inet_address(vm, host, address.to_string())?));
            }
            ("getAllByName", "(Ljava/lang/String;)[Ljava/net/InetAddress;") => {
                let host = arg_string(vm, _args, 0)?;
                return Ok(Some(inet_address_array(
                    vm,
                    &host,
                    resolve_host(vm, &host)?,
                )?));
            }
            _ => return Ok(None),
        }
    }
    if class == SSL_CONTEXT && matches!(name, "getInstance" | "getDefault") {
        let object = vm
            .heap
            .alloc_instance(SSL_CONTEXT.to_string(), Vec::new())?;
        return Ok(Some(Value::Obj(object)));
    }
    let target = match (class, name) {
        (SOCKET_FACTORY, "getDefault") => SOCKET_FACTORY,
        (SSL_SOCKET_FACTORY, "getDefault") => SSL_SOCKET_FACTORY,
        _ => return Ok(None),
    };
    let object = vm.heap.alloc_instance(target.to_string(), Vec::new())?;
    Ok(Some(Value::Obj(object)))
}

pub(crate) fn instance_intrinsic(
    vm: &mut Engine,
    recv_class: &str,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if recv_class == SSL_CONTEXT {
        match name {
            "init" => return Ok(Some(Value::Null)),
            "getSocketFactory" if sig == "()Ljavax/net/ssl/SSLSocketFactory;" => {
                let factory = vm
                    .heap
                    .alloc_instance(SSL_SOCKET_FACTORY.to_string(), Vec::new())?;
                return Ok(Some(Value::Obj(factory)));
            }
            _ => return Ok(None),
        }
    }

    if recv_class == SSL_SOCKET_FACTORY {
        if name != "createSocket" {
            return Ok(None);
        }
        match sig {
            "()Ljava/net/Socket;" | "()Ljavax/net/ssl/SSLSocket;" => {
                return Ok(Some(Value::Obj(create_socket_with_class(vm, SSL_SOCKET)?)));
            }
            "(Ljava/lang/String;I)Ljava/net/Socket;"
            | "(Ljava/lang/String;I)Ljavax/net/ssl/SSLSocket;" => {
                let host = arg_string(vm, args, 0)?;
                let port = arg_int(args, 1)?;
                let socket = create_connected_tls_socket(vm, &host, &host, port)?;
                return Ok(Some(Value::Obj(socket)));
            }
            "(Ljava/net/InetAddress;I)Ljava/net/Socket;"
            | "(Ljava/net/InetAddress;I)Ljavax/net/ssl/SSLSocket;" => {
                let address = arg_obj(args, 0).ok_or_else(|| {
                    exception("Ljava/lang/NullPointerException;", "address is null")
                })?;
                let connect_host = inet_address_literal(vm, address)?;
                let tls_host = inet_address_host(vm, address)?;
                let port = arg_int(args, 1)?;
                let socket = create_connected_tls_socket(vm, &connect_host, &tls_host, port)?;
                return Ok(Some(Value::Obj(socket)));
            }
            _ => {
                return Err(not_implemented(format!(
                    "{recv_class}->createSocket{sig}: unsupported SSLSocketFactory overload"
                ))
                .into())
            }
        }
    }

    if recv_class == SOCKET_FACTORY {
        if name != "createSocket" {
            return Ok(None);
        }
        match sig {
            "()Ljava/net/Socket;" => return Ok(Some(Value::Obj(create_socket(vm)?))),
            "(Ljava/lang/String;I)Ljava/net/Socket;" => {
                let host = arg_string(vm, args, 0)?;
                let port = arg_int(args, 1)?;
                let socket = create_connected_socket(vm, &host, port)?;
                return Ok(Some(Value::Obj(socket)));
            }
            "(Ljava/net/InetAddress;I)Ljava/net/Socket;" => {
                let address = arg_obj(args, 0).ok_or_else(|| {
                    exception("Ljava/lang/NullPointerException;", "address is null")
                })?;
                let host = inet_address_literal(vm, address)?;
                let port = arg_int(args, 1)?;
                let socket = create_connected_socket(vm, &host, port)?;
                return Ok(Some(Value::Obj(socket)));
            }
            _ => {
                return Err(not_implemented(format!(
                    "{recv_class}->createSocket{sig}: unsupported SocketFactory overload"
                ))
                .into())
            }
        }
    }

    if recv_class == INET_SOCKET_ADDRESS {
        match (name, sig) {
            ("<init>", "(Ljava/lang/String;I)V") => {
                let host = arg_string(vm, args, 0)?;
                let port = arg_int(args, 1)?;
                if host.is_empty() || host.len() > MAX_HOST_BYTES {
                    return Err(illegal_argument("host name is empty or too long"));
                }
                if !(0..=65535).contains(&port) {
                    return Err(illegal_argument(format!("port out of range: {port}")));
                }
                let host_ref = crate::intrinsics::alloc_string(vm, host)?;
                crate::err::put_field_result(vm.heap.put_field(
                    recv,
                    "rd_host",
                    Value::Obj(host_ref),
                ))?;
                crate::err::put_field_result(vm.heap.put_field(recv, "rd_port", Value::Int(port)))?;
                return Ok(Some(Value::Null));
            }
            ("<init>", "(Ljava/net/InetAddress;I)V") => {
                let address = arg_obj(args, 0).ok_or_else(|| {
                    exception("Ljava/lang/NullPointerException;", "address is null")
                })?;
                let host = inet_address_host(vm, address)?;
                let address_literal = inet_address_literal(vm, address)?;
                let port = arg_int(args, 1)?;
                if !(0..=65535).contains(&port) {
                    return Err(illegal_argument(format!("port out of range: {port}")));
                }
                let host_ref = crate::intrinsics::alloc_string(vm, host)?;
                let address_ref = crate::intrinsics::alloc_string(vm, address_literal)?;
                crate::err::put_field_result(vm.heap.put_field(
                    recv,
                    "rd_host",
                    Value::Obj(host_ref),
                ))?;
                crate::err::put_field_result(vm.heap.put_field(
                    recv,
                    "rd_address",
                    Value::Obj(address_ref),
                ))?;
                crate::err::put_field_result(vm.heap.put_field(recv, "rd_port", Value::Int(port)))?;
                return Ok(Some(Value::Null));
            }
            ("getHostString", "()Ljava/lang/String;") | ("getHostName", "()Ljava/lang/String;") => {
                return Ok(Some(
                    vm.heap.get_field(recv, "rd_host").unwrap_or(Value::Null),
                ));
            }
            ("getPort", "()I") => {
                return Ok(Some(
                    vm.heap.get_field(recv, "rd_port").unwrap_or(Value::Int(0)),
                ));
            }
            ("getAddress", "()Ljava/net/InetAddress;") => {
                let host = match vm.heap.get_field(recv, "rd_host") {
                    Ok(Value::Obj(host)) => vm.heap.as_str(host).map(str::to_string).ok(),
                    _ => None,
                };
                let Some(host) = host else {
                    return Ok(Some(Value::Null));
                };
                let address = match vm.heap.get_field(recv, "rd_address") {
                    Ok(Value::Obj(address)) => vm.heap.as_str(address).map(str::to_string).ok(),
                    _ => None,
                };
                let address = match address {
                    Some(address) => address,
                    None => match resolve_host(vm, &host) {
                        Ok(addresses) => addresses[0].to_string(),
                        Err(VmExit::Exception(error))
                            if error.class == "Ljava/net/UnknownHostException;" =>
                        {
                            return Ok(Some(Value::Null));
                        }
                        Err(error) => return Err(error),
                    },
                };
                return Ok(Some(inet_address(vm, host, address)?));
            }
            _ => return Ok(None),
        }
    }

    if recv_class == INET_ADDRESS {
        match (name, sig) {
            ("getHostName", "()Ljava/lang/String;") => {
                return Ok(Some(
                    vm.heap.get_field(recv, "rd_host").unwrap_or(Value::Null),
                ));
            }
            ("getHostAddress", "()Ljava/lang/String;") => {
                return Ok(Some(
                    vm.heap.get_field(recv, "rd_address").unwrap_or(Value::Null),
                ));
            }
            ("isLoopbackAddress", "()Z") => {
                let address = match vm.heap.get_field(recv, "rd_address") {
                    Ok(Value::Obj(address)) => vm.heap.as_str(address).map(str::to_string).ok(),
                    _ => None,
                }
                .unwrap_or(inet_address_host(vm, recv)?);
                let is_loopback = address
                    .parse::<IpAddr>()
                    .is_ok_and(|address| address.is_loopback());
                return Ok(Some(Value::Int(i32::from(is_loopback))));
            }
            _ => return Ok(None),
        }
    }

    if recv_class == SOCKET || recv_class == SSL_SOCKET {
        if recv_class == SSL_SOCKET && name == "startHandshake" && sig == "()V" {
            ensure_socket_access(vm, recv)?;
            return Ok(Some(Value::Null));
        }
        if recv_class == SSL_SOCKET && name == "getSession" && sig == "()Ljavax/net/ssl/SSLSession;"
        {
            let session = vm
                .heap
                .alloc_instance(SSL_SESSION.to_string(), Vec::new())?;
            return Ok(Some(Value::Obj(session)));
        }
        if name == "<init>" {
            match sig {
                "()V" => {
                    register_socket(vm, recv)?;
                    return Ok(Some(Value::Null));
                }
                "(Ljava/lang/String;I)V" => {
                    let host = arg_string(vm, args, 0)?;
                    let port = arg_int(args, 1)?;
                    register_socket(vm, recv)?;
                    if let Err(error) = connect_socket(
                        vm,
                        recv,
                        &host,
                        &host,
                        port,
                        DEFAULT_CONNECT_TIMEOUT,
                        recv_class == SSL_SOCKET,
                    ) {
                        vm.tcp_sockets.remove(&recv);
                        return Err(error);
                    }
                    return Ok(Some(Value::Null));
                }
                "(Ljava/net/InetAddress;I)V" => {
                    let address = arg_obj(args, 0).ok_or_else(|| {
                        exception("Ljava/lang/NullPointerException;", "address is null")
                    })?;
                    let host = inet_address_literal(vm, address)?;
                    let port = arg_int(args, 1)?;
                    register_socket(vm, recv)?;
                    if let Err(error) = connect_socket(
                        vm,
                        recv,
                        &host,
                        &host,
                        port,
                        DEFAULT_CONNECT_TIMEOUT,
                        recv_class == SSL_SOCKET,
                    ) {
                        vm.tcp_sockets.remove(&recv);
                        return Err(error);
                    }
                    return Ok(Some(Value::Null));
                }
                _ => return Err(not_implemented(format!("{recv_class}-><init>{sig}")).into()),
            }
        }
        match (name, sig) {
            ("connect", "(Ljava/net/SocketAddress;)V")
            | ("connect", "(Ljava/net/SocketAddress;I)V") => {
                let address = arg_obj(args, 0).ok_or_else(|| {
                    exception("Ljava/lang/NullPointerException;", "endpoint is null")
                })?;
                let host = match vm.heap.get_field(address, "rd_address") {
                    Ok(Value::Obj(host)) => vm.heap.as_str(host).map(str::to_string).ok(),
                    _ => match vm.heap.get_field(address, "rd_host") {
                        Ok(Value::Obj(host)) => vm.heap.as_str(host).map(str::to_string).ok(),
                        _ => None,
                    },
                }
                .ok_or_else(|| illegal_argument("unsupported SocketAddress implementation"))?;
                let port = match vm.heap.get_field(address, "rd_port") {
                    Ok(Value::Int(port)) => port,
                    _ => return Err(illegal_argument("SocketAddress has no port")),
                };
                let timeout = timeout_from_millis(
                    args.get(1).map_or(0, |value| value.as_int().unwrap_or(-1)),
                    DEFAULT_CONNECT_TIMEOUT,
                    MAX_CONNECT_TIMEOUT,
                )?;
                connect_socket(
                    vm,
                    recv,
                    &host,
                    &host,
                    port,
                    timeout,
                    recv_class == SSL_SOCKET,
                )?;
                return Ok(Some(Value::Null));
            }
            ("getInputStream", "()Ljava/io/InputStream;") => {
                let state = socket_state(vm, recv)?;
                if !state.connected {
                    return Err(socket_exception("Socket is not connected"));
                }
                return Ok(Some(new_stream_wrapper(vm, INPUT_STREAM, recv)?));
            }
            ("getOutputStream", "()Ljava/io/OutputStream;") => {
                let state = socket_state(vm, recv)?;
                if !state.connected {
                    return Err(socket_exception("Socket is not connected"));
                }
                return Ok(Some(new_stream_wrapper(vm, OUTPUT_STREAM, recv)?));
            }
            ("setSoTimeout", "(I)V") => {
                let timeout =
                    timeout_from_millis(arg_int(args, 0)?, DEFAULT_READ_TIMEOUT, MAX_READ_TIMEOUT)?;
                let requested = arg_int(args, 0)?;
                let state = vm
                    .tcp_sockets
                    .get_mut(&recv)
                    .ok_or_else(|| socket_exception("Socket is closed"))?;
                if state.closed {
                    return Err(socket_exception("Socket is closed"));
                }
                state.read_timeout = timeout;
                state.reported_read_timeout_ms = requested;
                if state.connected {
                    if let Some(stream) = &state.stream {
                        stream.set_read_timeout(Some(timeout)).map_err(|error| {
                            exception("Ljava/net/SocketException;", error.to_string())
                        })?;
                    } else if let Some(stream) = &mut state.tls_stream {
                        stream
                            .sock
                            .set_read_timeout(Some(timeout))
                            .map_err(|error| {
                                exception("Ljava/net/SocketException;", error.to_string())
                            })?;
                    }
                }
                return Ok(Some(Value::Null));
            }
            ("getSoTimeout", "()I") => {
                let state = socket_state(vm, recv)?;
                return Ok(Some(Value::Int(state.reported_read_timeout_ms)));
            }
            ("setTcpNoDelay", "(Z)V") => {
                let enabled = arg_int(args, 0)? != 0;
                socket_set_nodelay(vm, recv, enabled)?;
                return Ok(Some(Value::Null));
            }
            ("isConnected", "()Z") => {
                let state = vm
                    .tcp_sockets
                    .get(&recv)
                    .ok_or_else(|| socket_exception("Socket is closed"))?;
                return Ok(Some(Value::Int(i32::from(state.connected))));
            }
            ("isClosed", "()Z") => {
                return Ok(Some(Value::Int(i32::from(
                    vm.tcp_sockets.get(&recv).is_none_or(|state| state.closed),
                ))));
            }
            ("isInputShutdown", "()Z") => {
                let state = socket_state(vm, recv)?;
                return Ok(Some(Value::Int(i32::from(state.input_shutdown))));
            }
            ("isOutputShutdown", "()Z") => {
                let state = socket_state(vm, recv)?;
                return Ok(Some(Value::Int(i32::from(state.output_shutdown))));
            }
            ("shutdownInput", "()V") => {
                ensure_socket_access(vm, recv)?;
                let state = vm
                    .tcp_sockets
                    .get_mut(&recv)
                    .ok_or_else(|| socket_exception("Socket is closed"))?;
                if state.closed || !state.connected {
                    return Err(socket_exception("Socket is not connected"));
                }
                state.input_shutdown = true;
                socket_shutdown(vm, recv, std::net::Shutdown::Read)?;
                return Ok(Some(Value::Null));
            }
            ("shutdownOutput", "()V") => {
                ensure_socket_access(vm, recv)?;
                let state = vm
                    .tcp_sockets
                    .get_mut(&recv)
                    .ok_or_else(|| socket_exception("Socket is closed"))?;
                if state.closed || !state.connected {
                    return Err(socket_exception("Socket is not connected"));
                }
                state.output_shutdown = true;
                socket_shutdown(vm, recv, std::net::Shutdown::Write)?;
                return Ok(Some(Value::Null));
            }
            ("getInetAddress", "()Ljava/net/InetAddress;") => {
                let state = socket_state(vm, recv)?;
                let Some(host) = state.host.clone() else {
                    return Ok(Some(Value::Null));
                };
                let address = state
                    .stream
                    .as_ref()
                    .and_then(|stream| stream.peer_addr().ok())
                    .or_else(|| {
                        state
                            .tls_stream
                            .as_ref()
                            .and_then(|stream| stream.get_ref().peer_addr().ok())
                    })
                    .map(|address| address.ip().to_string())
                    .unwrap_or_else(|| host.clone());
                return Ok(Some(inet_address(vm, host, address)?));
            }
            ("getPort", "()I") => {
                return Ok(Some(Value::Int(
                    socket_state(vm, recv)?.port.unwrap_or(0) as i32
                )));
            }
            ("close", "()V") => {
                let state = vm
                    .tcp_sockets
                    .get_mut(&recv)
                    .ok_or_else(|| socket_exception("Socket is closed"))?;
                if !state.closed {
                    state.closed = true;
                    state.stream.take();
                    state.tls_stream.take();
                }
                return Ok(Some(Value::Null));
            }
            _ => return Ok(None),
        }
    }

    if recv_class == INPUT_STREAM || recv_class == OUTPUT_STREAM {
        let socket = stream_socket(vm, recv)?;
        match (recv_class, name, sig) {
            (INPUT_STREAM, "read", "()I") => {
                if socket_state(vm, socket)?.input_shutdown {
                    return Ok(Some(Value::Int(-1)));
                }
                let mut byte = [0u8; 1];
                let count = socket_read(vm, socket, &mut byte)?;
                return Ok(Some(Value::Int(if count == 0 {
                    -1
                } else {
                    byte[0] as i32
                })));
            }
            (INPUT_STREAM, "read", "([B)I") | (INPUT_STREAM, "read", "([BII)I") => {
                let array = arg_obj(args, 0).ok_or_else(|| {
                    exception("Ljava/lang/NullPointerException;", "buffer is null")
                })?;
                if vm.heap.class_of(array)? != "[B" {
                    return Err(illegal_argument("buffer must be a byte array"));
                }
                let (offset, length) = if sig == "([B)I" {
                    let len = vm.heap.as_array_elems(array)?.0.len();
                    (0usize, len)
                } else {
                    let offset = arg_int(args, 1)?;
                    let length = arg_int(args, 2)?;
                    if offset < 0 || length < 0 {
                        return Err(exception(
                            "Ljava/lang/IndexOutOfBoundsException;",
                            "negative offset or length",
                        ));
                    }
                    (offset as usize, length as usize)
                };
                let array_len = vm.heap.as_array_elems(array)?.0.len();
                if offset > array_len || length > array_len.saturating_sub(offset) {
                    return Err(exception(
                        "Ljava/lang/IndexOutOfBoundsException;",
                        "buffer range out of bounds",
                    ));
                }
                if length == 0 {
                    return Ok(Some(Value::Int(0)));
                }
                if socket_state(vm, socket)?.input_shutdown {
                    return Ok(Some(Value::Int(-1)));
                }
                let read_length = length.min(MAX_READ_BYTES);
                let mut bytes = vec![0; read_length];
                let count = socket_read(vm, socket, &mut bytes)?;
                if count == 0 {
                    return Ok(Some(Value::Int(-1)));
                }
                let elems = vm.heap.array_elems_mut(array).map_err(illegal_argument)?;
                for (slot, byte) in elems[offset..offset + count].iter_mut().zip(bytes.iter()) {
                    *slot = Value::Int(*byte as i8 as i32);
                }
                return Ok(Some(Value::Int(count as i32)));
            }
            (INPUT_STREAM, "available", "()I") => {
                return Err(not_implemented(format!(
                    "{INPUT_STREAM}->available: buffered-byte count is not modelled"
                ))
                .into())
            }
            (INPUT_STREAM, "close", "()V") | (OUTPUT_STREAM, "close", "()V") => {
                close_socket(vm, socket)?;
                return Ok(Some(Value::Null));
            }
            (OUTPUT_STREAM, "write", "(I)V") => {
                let byte = arg_int(args, 0)? as u8;
                if socket_state(vm, socket)?.output_shutdown {
                    return Err(exception(
                        "Ljava/io/IOException;",
                        "Socket output is shut down",
                    ));
                }
                socket_write_all(vm, socket, &[byte])?;
                return Ok(Some(Value::Null));
            }
            (OUTPUT_STREAM, "write", "([B)V") | (OUTPUT_STREAM, "write", "([BII)V") => {
                let array = arg_obj(args, 0).ok_or_else(|| {
                    exception("Ljava/lang/NullPointerException;", "buffer is null")
                })?;
                if vm.heap.class_of(array)? != "[B" {
                    return Err(illegal_argument("buffer must be a byte array"));
                }
                let (elems, kind) = vm.heap.as_array_elems(array)?;
                if kind != ElemKind::Int {
                    return Err(illegal_argument("buffer must be a byte array"));
                }
                let (offset, length) = if sig == "([B)V" {
                    (0, elems.len())
                } else {
                    let offset = arg_int(args, 1)?;
                    let length = arg_int(args, 2)?;
                    if offset < 0 || length < 0 {
                        return Err(exception(
                            "Ljava/lang/IndexOutOfBoundsException;",
                            "negative offset or length",
                        ));
                    }
                    (offset as usize, length as usize)
                };
                if offset > elems.len() || length > elems.len().saturating_sub(offset) {
                    return Err(exception(
                        "Ljava/lang/IndexOutOfBoundsException;",
                        "buffer range out of bounds",
                    ));
                }
                if length > MAX_WRITE_BYTES {
                    return Err(exception(
                        "Ljava/io/IOException;",
                        "socket write exceeds 1 MiB limit",
                    ));
                }
                if socket_state(vm, socket)?.output_shutdown {
                    return Err(exception(
                        "Ljava/io/IOException;",
                        "Socket output is shut down",
                    ));
                }
                let bytes: Vec<u8> = elems[offset..offset + length]
                    .iter()
                    .map(|value| value.as_int().unwrap_or(0) as u8)
                    .collect();
                for chunk in bytes.chunks(MAX_WRITE_CHUNK) {
                    socket_write_all(vm, socket, chunk)?;
                }
                return Ok(Some(Value::Null));
            }
            (OUTPUT_STREAM, "flush", "()V") => {
                socket_flush(vm, socket)?;
                return Ok(Some(Value::Null));
            }
            _ => return Ok(None),
        }
    }

    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::VmConfig;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    use rustls::server::ServerConnection;
    use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
    use std::thread;

    fn engine(target_sdk: u32, runtime_sdk: u32, local_grant: bool) -> Engine {
        let mut engine = Engine::new(vec![], VmConfig::default());
        engine.set_target_sdk(target_sdk);
        engine.set_runtime_sdk(runtime_sdk);
        let mut permissions = vec![INTERNET.to_string()];
        if local_grant {
            permissions.push(ACCESS_LOCAL_NETWORK.to_string());
        }
        engine.set_granted_permissions(permissions);
        engine
    }

    fn endpoint(ip: IpAddr) -> SocketAddr {
        SocketAddr::new(ip, 80)
    }

    #[test]
    fn tls_socket_handshake_validates_a_trusted_server_and_exchanges_plaintext() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind TLS listener");
        let address = listener.local_addr().expect("TLS listener address");
        let certified =
            rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).expect("certificate");
        let certificate = CertificateDer::from(certified.cert.der().to_vec());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            certified.signing_key.serialize_der(),
        ));
        let mut roots = RootCertStore::empty();
        roots.add(certificate.clone()).expect("add test root");
        set_test_tls_roots(roots);
        let config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![certificate], key)
            .expect("server TLS config");
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept TLS client");
            let connection = ServerConnection::new(Arc::new(config)).expect("server connection");
            let mut tls = StreamOwned::new(connection, stream);
            let mut request = [0; 4];
            tls.read_exact(&mut request).expect("read TLS request");
            assert_eq!(&request, b"ping");
            tls.write_all(b"pong").expect("write TLS response");
            tls.flush().expect("flush TLS response");
        });

        let mut engine = engine(36, 0, false);
        let socket =
            create_socket_with_class(&mut engine, SSL_SOCKET).expect("allocate SSL socket");
        connect_socket(
            &mut engine,
            socket,
            "127.0.0.1",
            "localhost",
            address.port() as i32,
            Duration::from_secs(5),
            true,
        )
        .expect("TLS handshake");
        socket_write_all(&mut engine, socket, b"ping").expect("write TLS plaintext");
        let mut response = [0; 4];
        socket_read(&mut engine, socket, &mut response).expect("read TLS plaintext");
        assert_eq!(&response, b"pong");
        close_socket(&mut engine, socket).expect("close TLS socket");
        server.join().expect("TLS server");
    }

    #[test]
    fn http_expired_deadline_fails_before_dns_or_connect() {
        let vm = engine(37, 37, false);
        let result = open_http_transport(
            &vm,
            "not-resolved.invalid",
            443,
            true,
            Duration::from_secs(5),
            Duration::from_secs(5),
            Instant::now(),
        );
        assert!(matches!(
            result,
            Err(VmExit::Exception(Throwable { class, .. }))
                if class == "Ljava/net/SocketTimeoutException;"
        ));
    }

    #[test]
    fn numeric_socket_addresses_skip_dns_workers() {
        let expected = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 443);
        assert_eq!(resolve_addresses("127.0.0.1", 443).unwrap(), vec![expected]);
    }

    #[test]
    fn numeric_inet_address_lookup_does_not_require_internet_permission() {
        let mut engine = Engine::new(vec![], VmConfig::default());
        engine.set_target_sdk(37);
        engine.set_runtime_sdk(37);
        engine.set_granted_permissions(std::iter::empty());
        assert_eq!(
            resolve_host(&engine, "192.168.1.8").unwrap(),
            vec![IpAddr::V4(Ipv4Addr::new(192, 168, 1, 8))]
        );
    }

    #[test]
    fn inet_address_connect_target_prefers_the_resolved_ip_literal() {
        let mut engine = engine(37, 37, false);
        let host =
            crate::intrinsics::alloc_string(&mut engine, "public.example".to_string()).unwrap();
        let address =
            crate::intrinsics::alloc_string(&mut engine, "192.168.1.8".to_string()).unwrap();
        let inet_address = engine
            .heap
            .alloc_instance(
                INET_ADDRESS.to_string(),
                vec![
                    ("rd_host".to_string(), Value::Obj(host)),
                    ("rd_address".to_string(), Value::Obj(address)),
                ],
            )
            .unwrap();
        assert_eq!(
            inet_address_literal(&engine, inet_address).unwrap(),
            "192.168.1.8"
        );
    }

    #[test]
    fn local_network_permission_revocation_blocks_existing_socket_io() {
        let mut engine = engine(37, 37, true);
        let peer = endpoint(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 8)));
        assert!(check_socket_access(&engine, "192.168.1.8", peer).is_ok());

        engine.set_granted_permissions([INTERNET.to_string()]);
        assert!(matches!(
            check_socket_access(&engine, "192.168.1.8", peer),
            Err(VmExit::Exception(Throwable { class, .. }))
                if class == "Ljava/net/SocketTimeoutException;"
        ));
    }

    #[test]
    fn api_37_denies_local_destinations_and_allows_loopback_and_public_addresses() {
        let engine = engine(37, 37, false);
        let local = endpoint(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 4)));
        assert!(matches!(
            permitted_addresses(&engine, "192.168.1.4", vec![local]),
            Err(VmExit::Exception(Throwable { class, .. }))
                if class == "Ljava/net/SocketTimeoutException;"
        ));

        let loopback = endpoint(IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(
            permitted_addresses(&engine, "127.0.0.1", vec![loopback]).unwrap(),
            vec![loopback]
        );

        let public = endpoint(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)));
        assert_eq!(
            permitted_addresses(&engine, "dns.example", vec![public]).unwrap(),
            vec![public]
        );
    }

    #[test]
    fn api_37_denies_local_dns_server_addresses_without_a_port_exception() {
        let engine = engine(37, 37, false);
        let local_dns = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)), 53);
        assert!(matches!(
            permitted_addresses(&engine, "router.example", vec![local_dns]),
            Err(VmExit::Exception(Throwable { class, .. }))
                if class == "Ljava/net/SocketTimeoutException;"
        ));
    }

    #[test]
    fn local_network_permission_grant_and_legacy_target_allow_local_addresses() {
        let local = endpoint(IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3)));
        let granted = engine(37, 37, true);
        assert_eq!(
            permitted_addresses(&granted, "10.1.2.3", vec![local]).unwrap(),
            vec![local]
        );

        let legacy = engine(36, 37, false);
        assert_eq!(
            permitted_addresses(&legacy, "10.1.2.3", vec![local]).unwrap(),
            vec![local]
        );
    }

    #[test]
    fn api_37_local_address_classification_covers_common_local_ranges() {
        for address in [
            IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3)),
            IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(169, 254, 1, 2)),
            IpAddr::V4(Ipv4Addr::new(172, 31, 1, 2)),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 2)),
            IpAddr::V4(Ipv4Addr::new(224, 0, 0, 1)),
            IpAddr::V4(Ipv4Addr::BROADCAST),
            IpAddr::V6(Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 1)),
            IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1)),
            IpAddr::V6(Ipv6Addr::new(0xfec0, 0, 0, 0, 0, 0, 0, 1)),
            IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1)),
            "::ffff:192.168.1.1".parse().unwrap(),
        ] {
            assert!(is_local_network_address(address), "{address}");
        }

        for loopback in [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            "::ffff:127.0.0.1".parse().unwrap(),
        ] {
            assert!(!is_local_network_address(loopback), "{loopback}");
        }

        assert!(!is_local_network_address(IpAddr::V4(Ipv4Addr::new(
            8, 8, 8, 8,
        ))));
    }

    #[test]
    fn api_37_filters_local_results_from_mixed_dns_answers() {
        let engine = engine(37, 37, false);
        let public = endpoint(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)));
        let local = endpoint(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7)));
        assert_eq!(
            permitted_addresses(&engine, "multi.example", vec![public, local]).unwrap(),
            vec![public]
        );
    }
}
