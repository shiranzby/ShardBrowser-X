//! Synthetic loopback services only. None of these tests reads settings,
//! credentials, the system proxy configuration or the user's profiles.

use super::connector::{self, ProxyHop, ProxyKind, Target};
use super::tunnel::Tunnel;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

const SHORT: Duration = Duration::from_secs(3);

async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(SHORT, future)
        .await
        .expect("loopback test deadline")
}

fn hop(addr: SocketAddr, kind: ProxyKind) -> ProxyHop {
    ProxyHop {
        kind,
        host: addr.ip().to_string(),
        port: addr.port(),
        username: String::new(),
        password: String::new(),
        hy2: None,
    }
}

fn target() -> Target {
    Target::new("remote-proxy.invalid", 1080).unwrap()
}

#[cfg(windows)]
#[tokio::test]
async fn windows_tcp_listener_accepted_and_outbound_sockets_are_not_inheritable() {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT};

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (accepted, outbound) = within(async {
        tokio::join!(
            listener.accept(),
            TcpStream::connect(listener.local_addr().unwrap())
        )
    })
    .await;
    let (accepted, _) = accepted.unwrap();
    let outbound = outbound.unwrap();
    for (kind, socket) in [
        ("listener", listener.as_raw_socket()),
        ("accepted", accepted.as_raw_socket()),
        ("outbound", outbound.as_raw_socket()),
    ] {
        let mut flags = 0;
        assert_ne!(
            unsafe { GetHandleInformation(socket as _, &mut flags) },
            0,
            "read {kind} socket handle flags: {}",
            std::io::Error::last_os_error()
        );
        assert_eq!(
            flags & HANDLE_FLAG_INHERIT,
            0,
            "the Engine must not inherit the {kind} socket; keep Mio's Windows socket fix"
        );
    }
}

/// Query the kernel table, not the tunnel's own completion bookkeeping.
/// The original address and PID exclude unrelated listeners in parallel tests.
#[cfg(windows)]
fn windows_listener_owned(addr: SocketAddr, pid: u32) -> bool {
    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetExtendedTcpTable(
            table: *mut std::ffi::c_void,
            size: *mut u32,
            order: i32,
            family: u32,
            class: i32,
            reserved: u32,
        ) -> u32;
    }
    let mut size = 0;
    let mut table = Vec::<u32>::new();
    // AF_INET, TCP_TABLE_OWNER_PID_LISTENER. A parallel listener can grow the
    // table between size/read; retry only this bounded local table read.
    for _ in 0..3 {
        let result = unsafe {
            GetExtendedTcpTable(
                if table.is_empty() {
                    std::ptr::null_mut()
                } else {
                    table.as_mut_ptr().cast()
                },
                &mut size,
                0,
                2,
                3,
                0,
            )
        };
        if result == 122 {
            table.resize((size as usize + 3) / 4, 0);
            continue;
        }
        assert_eq!(result, 0, "read the Windows listener table");
        assert!(!table.is_empty() && table[0] as usize <= (table.len() - 1) / 6);
        return table[1..]
            .chunks_exact(6)
            .take(table[0] as usize)
            .any(|row| {
                row[0] == 2
                    && std::net::IpAddr::V4(std::net::Ipv4Addr::from(row[1].to_ne_bytes()))
                        == addr.ip()
                    && u16::from_be(row[2] as u16) == addr.port()
                    && row[5] == pid
            });
    }
    panic!("Windows listener table kept changing during the bounded read");
}

#[cfg(windows)]
#[tokio::test]
async fn windows_tunnel_closes_its_os_listener_while_a_spawned_child_stays_alive() {
    use std::process::Stdio;

    let second = echo().await;
    let first = http_forward(second.addr).await;
    let tunnel = Tunnel::bind(hop(first.addr, ProxyKind::Http), target())
        .await
        .unwrap();
    let addr = tunnel.addr();
    let completed = tunnel.closed_signal();
    let mut browser = TcpStream::connect(addr).await.unwrap();
    roundtrip(&mut browser, b"before-child-spawn").await;
    assert!(windows_listener_owned(addr, std::process::id()));

    let control_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "proxy_chain::integration_tests::tracker_child_waits_for_its_control_connection",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(
            "SHARD_CHAIN_SYNTHETIC_CHILD_CONTROL",
            control_listener.local_addr().unwrap().to_string(),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x08000000)
        .kill_on_drop(true);
    let mut child = command.spawn().unwrap();
    let (mut control, _) = tokio::time::timeout(Duration::from_secs(15), control_listener.accept())
        .await
        .unwrap()
        .unwrap();
    drop(control_listener);
    assert!(
        child.try_wait().unwrap().is_none(),
        "the controlled child must be alive before closure"
    );

    let closed_result = tunnel.close_and_wait().await;
    let worker_finished = *completed.borrow();
    let active = tunnel.active_connections();
    let still_listening = windows_listener_owned(addr, std::process::id());
    // Windows may discard a post-close SYN instead of returning 10061. The
    // kernel listener row is the ownership assertion; either closed outcome
    // is acceptable here, but a completed TCP handshake is not.
    let new_connection = tokio::time::timeout(SHORT, TcpStream::connect(addr)).await;
    let new_handshake = matches!(&new_connection, Ok(Ok(_)));
    drop(new_connection);
    let old_connection = tokio::time::timeout(SHORT, browser.read(&mut [0; 1])).await;
    let old_closed = matches!(old_connection, Ok(Ok(0)) | Ok(Err(_)));
    let child_still_alive = child.try_wait().unwrap().is_none();

    // Clean up before asserting the old dependency's expected failure. Only
    // this exact child is controlled; no user process or executable-name kill.
    control.write_all(&[1]).await.unwrap();
    let child_exited = match tokio::time::timeout(Duration::from_secs(15), child.wait()).await {
        Ok(result) => result.unwrap().success(),
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            false
        }
    };
    tunnel.shutdown().await;
    assert!(
        child_exited && child_still_alive,
        "the child must survive tunnel closure and then exit under control"
    );
    assert!(
        closed_result.is_ok() && worker_finished && active == 0,
        "tunnel task/flow cleanup must complete"
    );
    assert!(
        !still_listening,
        "a child inherited the original OS listener after the worker finished"
    );
    assert!(
        !new_handshake,
        "a closed tunnel must not accept a new TCP connection while the child is alive"
    );
    assert!(
        old_closed,
        "the original flow must close while the child is alive"
    );
}

#[tokio::test]
async fn tcp_dial_retries_a_failed_connection_once_before_protocol_bytes() {
    let mut attempts = 0;
    let start = tokio::time::Instant::now();
    let connected = connector::retry_tcp_dial(Duration::from_millis(500), || {
        attempts += 1;
        let attempt = attempts;
        async move {
            if attempt == 1 {
                Err(std::io::ErrorKind::ConnectionRefused.into())
            } else {
                Ok(42)
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(connected, 42);
    assert_eq!(attempts, 2);
    assert!(start.elapsed() < Duration::from_millis(500));
}

#[tokio::test]
async fn tcp_dial_retries_a_dropped_syn_and_preserves_the_original_total_budget() {
    let mut attempts = 0;
    let start = tokio::time::Instant::now();
    let connected = connector::retry_tcp_dial(Duration::from_millis(200), || {
        attempts += 1;
        let attempt = attempts;
        async move {
            if attempt == 1 {
                std::future::pending::<()>().await;
            }
            Ok::<_, std::io::Error>(42)
        }
    })
    .await
    .unwrap();
    assert_eq!(connected, 42);
    assert_eq!(attempts, 2);
    assert!(start.elapsed() >= Duration::from_millis(100));
    assert!(start.elapsed() < Duration::from_millis(500));

    let mut attempts = 0;
    let start = tokio::time::Instant::now();
    let error = connector::retry_tcp_dial(Duration::from_millis(200), || {
        attempts += 1;
        std::future::pending::<std::io::Result<()>>()
    })
    .await
    .unwrap_err();
    assert_eq!(error, connector::TcpDialError::Timeout);
    assert_eq!(attempts, 2);
    assert!(start.elapsed() >= Duration::from_millis(200));
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "two attempts must share one 200ms budget"
    );

    let mut attempts = 0;
    let error = connector::retry_tcp_dial(Duration::ZERO, || {
        attempts += 1;
        async { Ok::<_, std::io::Error>(()) }
    })
    .await
    .unwrap_err();
    assert_eq!(error, connector::TcpDialError::Timeout);
    assert_eq!(attempts, 0);
}

#[tokio::test]
async fn tcp_second_dial_is_reached_before_the_shortest_preflight_deadline() {
    // The transparent relay has the production 12s TCP budget, while a
    // readiness target has only 3s. A lost first SYN must not postpone the
    // second dial until every preflight client has already abandoned it.
    let mut attempts = 0;
    let connected = tokio::time::timeout(
        Duration::from_secs(3),
        connector::retry_tcp_dial(connector::CONNECT_TIMEOUT, || {
            attempts += 1;
            let attempt = attempts;
            async move {
                if attempt == 1 {
                    std::future::pending::<()>().await;
                }
                Ok::<_, std::io::Error>(42)
            }
        }),
    )
    .await;
    assert!(matches!(connected, Ok(Ok(42))),
        "a second TCP dial must be usable before the 3s preflight deadline; attempts={attempts}, result={connected:?}");
    assert_eq!(attempts, 2, "only TCP dialing may be retried once");
}

#[tokio::test]
async fn tcp_second_dial_keeps_the_remaining_original_budget() {
    let mut attempts = 0;
    let connected = connector::retry_tcp_dial(connector::CONNECT_TIMEOUT, || {
        attempts += 1;
        let attempt = attempts;
        async move {
            if attempt == 1 {
                std::future::pending::<()>().await;
            }
            // Only the first dial has the 2s cap. A valid second dial may
            // take longer while remaining within the original 12s budget.
            tokio::time::sleep(Duration::from_millis(2200)).await;
            Ok::<_, std::io::Error>(42)
        }
    })
    .await
    .unwrap();
    assert_eq!(connected, 42);
    assert_eq!(attempts, 2);
}

#[tokio::test]
async fn tcp_retry_does_not_replay_proxy_authentication_connect_or_protocol_failures() {
    for (kind, response, expected) in [
        (ProxyKind::Http, Some(407), "system_proxy_auth_failed"),
        (ProxyKind::Http, Some(403), "system_proxy_connect_refused"),
        (ProxyKind::Http, None, "system_proxy_io_failed"),
        (ProxyKind::Socks5, None, "system_proxy_auth_failed"),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let first = hop(listener.local_addr().unwrap(), kind);
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            if kind == ProxyKind::Socks5 {
                let _ = socks_greeting(&mut socket).await;
                socket.write_all(&[5, 255]).await.unwrap();
            } else {
                let _ = http_head(&mut socket).await;
                if let Some(status) = response {
                    socket
                        .write_all(
                            format!(
                                "HTTP/1.1 {status} Synthetic refusal\r\nContent-Length: 0\r\n\r\n"
                            )
                            .as_bytes(),
                        )
                        .await
                        .unwrap();
                }
            }
            drop(socket);
            tokio::time::timeout(Duration::from_millis(150), listener.accept())
                .await
                .is_ok()
        });
        assert_eq!(
            within(connector::connect(&first, &target()))
                .await
                .err()
                .unwrap()
                .code,
            expected
        );
        assert!(
            !server.await.unwrap(),
            "a failure after TCP connected must never create a second connection"
        );
    }
}

#[tokio::test]
async fn explicit_system_listener_resolves_each_actual_connect_and_refuses_udp_and_direct_pac() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let first_addr = listener.local_addr().unwrap();
    let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
    let received = requests.clone();
    let worker = tokio::spawn(async move {
        let mut clients = JoinSet::new();
        loop {
            tokio::select! {
                _=clients.join_next(),if !clients.is_empty()=>{},
                accepted=listener.accept()=>{let (mut socket,_)=accepted.unwrap();let received=received.clone();clients.spawn(async move{
                    let head=http_head(&mut socket).await;received.lock().unwrap().push(String::from_utf8(head).unwrap());
                    socket.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
                    let mut byte=[0];if socket.read_exact(&mut byte).await.is_ok(){socket.write_all(&byte).await.unwrap();}
                });}
            }
        }
    });
    let resolved = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = resolved.clone();
    let resolver: super::tunnel::SystemResolver = Arc::new(move |target| {
        seen.lock().unwrap().push(target);
        Box::pin(async move {
            Ok(super::detect_windows::ResolvedProxy::manual(hop(
                first_addr,
                ProxyKind::Http,
            )))
        })
    });
    let tunnel = Tunnel::bind_system_with_resolver(resolver).await.unwrap();
    let proxy = hop(tunnel.addr(), ProxyKind::Socks5);
    for name in ["first-destination.invalid", "other-destination.invalid"] {
        let target = Target::new(name, 443).unwrap();
        let mut stream = within(connector::connect(&proxy, &target)).await.unwrap();
        stream.write_all(b"x").await.unwrap();
        let mut echo = [0];
        stream.read_exact(&mut echo).await.unwrap();
        assert_eq!(&echo, b"x");
    }
    assert_eq!(
        resolved
            .lock()
            .unwrap()
            .iter()
            .map(|t| t.host.clone())
            .collect::<Vec<_>>(),
        ["first-destination.invalid", "other-destination.invalid"]
    );
    assert!(requests.lock().unwrap()[1].starts_with("CONNECT other-destination.invalid:443 "));
    let mut udp = TcpStream::connect(tunnel.addr()).await.unwrap();
    udp.write_all(&[5, 1, 0]).await.unwrap();
    let mut accepted = [0; 2];
    udp.read_exact(&mut accepted).await.unwrap();
    udp.write_all(&[5, 3, 0, 1, 127, 0, 0, 1, 0, 1])
        .await
        .unwrap();
    let mut refused = [0; 10];
    udp.read_exact(&mut refused).await.unwrap();
    assert_eq!(refused[1], 7);
    assert_eq!(
        resolved.lock().unwrap().len(),
        2,
        "UDP cannot trigger a system route"
    );
    tunnel.shutdown().await;
    worker.abort();
    let _ = worker.await;
    let destination = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let resolver: super::tunnel::SystemResolver = Arc::new(|_| {
        Box::pin(async {
            Err(super::error::ChainError::new(
                "proxy_chain_auto_direct_refused",
                "system_proxy",
                "PAC returned DIRECT; explicit system routing requires a proxy.",
            ))
        })
    });
    let tunnel = Tunnel::bind_system_with_resolver(resolver).await.unwrap();
    assert!(within(connector::connect(
        &hop(tunnel.addr(), ProxyKind::Socks5),
        &Target::new("127.0.0.1", destination.local_addr().unwrap().port()).unwrap()
    ))
    .await
    .is_err());
    assert!(
        tokio::time::timeout(Duration::from_millis(100), destination.accept())
            .await
            .is_err(),
        "system refusal never dials the website directly"
    );
    tunnel.shutdown().await;
}

#[tokio::test]
async fn explicit_https_first_hop_verifies_certificate_and_original_host() {
    use rustls::pki_types::PrivatePkcs8KeyDer;
    let certified = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let cert = certified.cert.der().clone();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let server = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.clone()],
            PrivatePkcs8KeyDer::from(certified.key_pair.serialize_der()).into(),
        )
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let received = calls.clone();
    let task = tokio::spawn(async move {
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server));
        let mut clients = JoinSet::new();
        loop {
            tokio::select! {
                _=clients.join_next(),if !clients.is_empty()=>{},
                accepted=listener.accept()=>{let (raw,_)=accepted.unwrap();let acceptor=acceptor.clone();let received=received.clone();clients.spawn(async move{
                    let Ok(mut stream)=acceptor.accept(raw).await else{return;};let mut head=Vec::new();while !head.ends_with(b"\r\n\r\n"){let Ok(b)=stream.read_u8().await else{return;};head.push(b);}
                    assert!(head.starts_with(b"CONNECT remote-proxy.invalid:1080 HTTP/1.1"));received.fetch_add(1,Ordering::SeqCst);stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
                });}
            }
        }
    });
    let first = hop(addr, ProxyKind::Https);
    assert_eq!(
        within(connector::connect(&first, &target()))
            .await
            .err()
            .unwrap()
            .code,
        "system_proxy_tls_failed"
    );
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert).unwrap();
    let client = Arc::new(
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );
    let mut wrong = first.clone();
    wrong.host = "localhost".into();
    assert_eq!(
        within(connector::connect_with_tls_config(
            &wrong,
            &target(),
            SHORT,
            Some(client.clone())
        ))
        .await
        .err()
        .unwrap()
        .code,
        "system_proxy_tls_failed"
    );
    drop(
        within(connector::connect_with_tls_config(
            &first,
            &target(),
            SHORT,
            Some(client),
        ))
        .await
        .unwrap(),
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "only trusted matching TLS sends CONNECT"
    );
    task.abort();
    let _ = task.await;
}

async fn http_head(stream: &mut TcpStream) -> Vec<u8> {
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") {
        bytes.push(stream.read_u8().await.unwrap());
        assert!(bytes.len() <= 20_000);
    }
    bytes
}

async fn socks_greeting(stream: &mut TcpStream) -> Vec<u8> {
    assert_eq!(stream.read_u8().await.unwrap(), 5);
    let n = stream.read_u8().await.unwrap() as usize;
    let mut methods = vec![0; n];
    stream.read_exact(&mut methods).await.unwrap();
    methods
}

async fn socks_request(stream: &mut TcpStream) -> Vec<u8> {
    let mut bytes = vec![0; 4];
    stream.read_exact(&mut bytes).await.unwrap();
    assert_eq!(&bytes[..3], &[5, 1, 0]);
    let size = match bytes[3] {
        1 => 4,
        4 => 16,
        3 => {
            let n = stream.read_u8().await.unwrap();
            bytes.push(n);
            n as usize
        }
        _ => panic!("invalid test address type"),
    };
    let mut rest = vec![0; size + 2];
    stream.read_exact(&mut rest).await.unwrap();
    bytes.extend_from_slice(&rest);
    bytes
}

#[test]
fn configuration_rejects_authorities_control_characters_and_zero_ports() {
    for host in [
        "",
        "host:123",
        "https://proxy.invalid",
        "user@proxy.invalid",
        "proxy\r\nInjected: x",
        "a b",
        "a/b",
        "[bad]",
        "127.0.0.1%00",
    ] {
        assert!(Target::new(host, 80).is_err(), "must reject invalid host");
    }
    assert!(Target::new("proxy.invalid", 0).is_err());
    let mut p = hop("127.0.0.1:1234".parse().unwrap(), ProxyKind::Http);
    p.username = "unsafe:user".into();
    assert!(connector::validate(&p, &target()).is_err());
    p.username = "valid".into();
    p.password = "bad\r\n".into();
    assert!(connector::validate(&p, &target()).is_err());
}

#[test]
fn hostnames_are_idna_and_ipv6_is_not_confused_with_a_port() {
    assert_eq!(
        Target::new("[2001:db8::1]", 1080).unwrap().host,
        "2001:db8::1"
    );
    assert_eq!(
        Target::new("bücher.example", 1080).unwrap().host,
        "xn--bcher-kva.example"
    );
}

#[test]
fn socks_credentials_are_validated_by_utf8_byte_length() {
    let mut p = hop("127.0.0.1:1234".parse().unwrap(), ProxyKind::Socks5);
    p.username = "é".repeat(128);
    assert!(connector::validate(&p, &target()).is_err());
    p.username = "é".repeat(127);
    assert!(connector::validate(&p, &target()).is_ok());
    p.username.clear();
    p.password = "password".into();
    assert!(connector::validate(&p, &target()).is_err());
}

#[test]
fn debugging_and_configuration_errors_do_not_expose_credentials() {
    let mut p = hop("127.0.0.1:1234".parse().unwrap(), ProxyKind::Http);
    p.username = "secret-user".into();
    p.password = "secret-password".into();
    let debug = format!("{p:?}");
    assert!(!debug.contains("secret-user"));
    assert!(!debug.contains("secret-password"));
    p.host = "secret-password@bad".into();
    let error = connector::validate(&p, &target()).unwrap_err();
    assert!(!format!("{error:?} {error}").contains("secret-password"));
}

#[tokio::test]
async fn http_connect_preserves_pipelined_bytes_and_keeps_credentials_at_the_first_hop() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut p = hop(listener.local_addr().unwrap(), ProxyKind::Http);
    p.username = "first-user".into();
    p.password = "first-password".into();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let head = String::from_utf8(http_head(&mut stream).await).unwrap();
        assert!(head.starts_with("CONNECT remote-proxy.invalid:1080 HTTP/1.1\r\n"));
        assert!(head.contains("Host: remote-proxy.invalid:1080\r\n"));
        assert!(
            head.contains("Proxy-Authorization: Basic Zmlyc3QtdXNlcjpmaXJzdC1wYXNzd29yZA==\r\n")
        );
        stream
            .write_all(b"HTTP/1.1 200 Connection established\r\nX-Test: yes\r\n\r\n\x05\x02payload")
            .await
            .unwrap();
    });
    let mut stream = within(connector::connect(&p, &target())).await.unwrap();
    let mut payload = [0; 9];
    within(stream.read_exact(&mut payload)).await.unwrap();
    assert_eq!(&payload, b"\x05\x02payload");
    within(server).await.unwrap();
}

#[tokio::test]
async fn http_connect_formats_an_ipv6_authority() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = hop(listener.local_addr().unwrap(), ProxyKind::Http);
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        assert!(http_head(&mut stream)
            .await
            .starts_with(b"CONNECT [2001:db8::1]:4104 HTTP/1.1\r\n"));
        stream.write_all(b"HTTP/1.0 200 OK\r\n\r\n").await.unwrap();
    });
    within(connector::connect(
        &p,
        &Target::new("2001:db8::1", 4104).unwrap(),
    ))
    .await
    .unwrap();
    within(server).await.unwrap();
}

#[tokio::test]
async fn http_refusals_are_distinct_and_never_echo_response_secrets() {
    for (response, code) in [
        (
            "HTTP/1.1 407 secret-password\r\nProxy-Authenticate: secret-password\r\n\r\n",
            "system_proxy_auth_failed",
        ),
        (
            "HTTP/1.1 403 secret-password\r\n\r\n",
            "system_proxy_connect_refused",
        ),
        (
            "HTTP/1.1 500 secret-password\r\n\r\n",
            "system_proxy_connect_refused",
        ),
        (
            "HTTP/1.1 2000 secret-password\r\n\r\n",
            "system_proxy_protocol_error",
        ),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p = hop(listener.local_addr().unwrap(), ProxyKind::Http);
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            http_head(&mut stream).await;
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        let error = within(connector::connect(&p, &target())).await.unwrap_err();
        assert_eq!(error.code, code);
        assert!(!format!("{error:?} {error}").contains("secret-password"));
        within(server).await.unwrap();
    }
}

#[tokio::test]
async fn http_partial_closed_and_oversized_replies_fail() {
    for response in [b"HTTP/1.1 200 OK\r\n".to_vec(), vec![b'x'; 16 * 1024 + 1]] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p = hop(listener.local_addr().unwrap(), ProxyKind::Http);
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            http_head(&mut stream).await;
            let _ = stream.write_all(&response).await;
        });
        assert!(within(connector::connect(&p, &target())).await.is_err());
        within(server).await.unwrap();
    }
}

#[tokio::test]
async fn a_silent_system_proxy_has_one_total_handshake_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = hop(listener.local_addr().unwrap(), ProxyKind::Http);
    let server = tokio::spawn(async move {
        let (_stream, _) = listener.accept().await.unwrap();
        std::future::pending::<()>().await;
    });
    let error = within(connector::connect_with_timeout(
        &p,
        &target(),
        Duration::from_millis(120),
    ))
    .await
    .unwrap_err();
    assert_eq!(error.code, "system_proxy_timeout");
    server.abort();
}

#[tokio::test]
async fn socks_no_auth_connect_leaves_the_second_proxy_bytes_untouched() {
    for bound in [
        vec![1, 127, 0, 0, 1, 0, 0],
        vec![3, 3, b'd', b'n', b's', 0, 0],
        {
            let mut b = vec![4];
            b.extend([0; 18]);
            b
        },
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p = hop(listener.local_addr().unwrap(), ProxyKind::Socks5);
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            assert_eq!(socks_greeting(&mut stream).await, [0]);
            stream.write_all(&[5, 0]).await.unwrap();
            let request = socks_request(&mut stream).await;
            assert_eq!(
                request[3], 3,
                "second proxy hostname is resolved at the first hop"
            );
            assert_eq!(&request[5..request.len() - 2], b"remote-proxy.invalid");
            let mut reply = vec![5, 0, 0];
            reply.extend(bound);
            reply.extend(b"second");
            stream.write_all(&reply).await.unwrap();
        });
        let mut stream = within(connector::connect(&p, &target())).await.unwrap();
        let mut bytes = [0; 6];
        within(stream.read_exact(&mut bytes)).await.unwrap();
        assert_eq!(&bytes, b"second");
        within(server).await.unwrap();
    }
}

#[tokio::test]
async fn socks_username_password_exchange_follows_the_selected_method() {
    for authenticate in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut p = hop(listener.local_addr().unwrap(), ProxyKind::Socks5);
        p.username = "first-user".into();
        p.password = "first-password".into();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            assert_eq!(socks_greeting(&mut stream).await, [0, 2]);
            stream
                .write_all(&[5, if authenticate { 2 } else { 0 }])
                .await
                .unwrap();
            if authenticate {
                assert_eq!(stream.read_u8().await.unwrap(), 1);
                let n = stream.read_u8().await.unwrap() as usize;
                let mut user = vec![0; n];
                stream.read_exact(&mut user).await.unwrap();
                assert_eq!(user, b"first-user");
                let n = stream.read_u8().await.unwrap() as usize;
                let mut pass = vec![0; n];
                stream.read_exact(&mut pass).await.unwrap();
                assert_eq!(pass, b"first-password");
                stream.write_all(&[1, 0]).await.unwrap();
            }
            socks_request(&mut stream).await;
            stream
                .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
                .await
                .unwrap();
        });
        within(connector::connect(&p, &target())).await.unwrap();
        within(server).await.unwrap();
    }
}

#[tokio::test]
async fn socks_authentication_and_connect_errors_have_safe_codes() {
    for (greeting, auth, reply, code) in [
        (vec![4, 0], None, None, "system_proxy_protocol_error"),
        (vec![5, 3], None, None, "system_proxy_protocol_error"),
        (vec![5, 255], None, None, "system_proxy_auth_failed"),
        (
            vec![5, 2],
            Some(vec![1, 1]),
            None,
            "system_proxy_auth_failed",
        ),
        (
            vec![5, 2],
            Some(vec![2, 0]),
            None,
            "system_proxy_protocol_error",
        ),
        (
            vec![5, 0],
            None,
            Some(vec![5, 5, 0, 1]),
            "system_proxy_connect_refused",
        ),
        (
            vec![5, 0],
            None,
            Some(vec![5, 0, 1, 1]),
            "system_proxy_protocol_error",
        ),
        (
            vec![5, 0],
            None,
            Some(vec![5, 0, 0, 9]),
            "system_proxy_protocol_error",
        ),
        (
            vec![5, 0],
            None,
            Some(vec![5, 0, 0, 3, 0]),
            "system_proxy_protocol_error",
        ),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut p = hop(listener.local_addr().unwrap(), ProxyKind::Socks5);
        p.username = "user".into();
        p.password = "secret-password".into();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            socks_greeting(&mut stream).await;
            stream.write_all(&greeting).await.unwrap();
            if let Some(auth) = auth {
                let mut bytes = vec![0; 1 + 1 + 4 + 1 + 15];
                stream.read_exact(&mut bytes).await.unwrap();
                stream.write_all(&auth).await.unwrap();
            }
            if let Some(reply) = reply {
                socks_request(&mut stream).await;
                stream.write_all(&reply).await.unwrap();
            }
        });
        let error = within(connector::connect(&p, &target())).await.unwrap_err();
        assert_eq!(error.code, code);
        assert!(!format!("{error:?}").contains("secret-password"));
        within(server).await.unwrap();
    }
}

#[tokio::test]
async fn socks_ipv6_destination_is_encoded_as_an_ip() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = hop(listener.local_addr().unwrap(), ProxyKind::Socks5);
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        socks_greeting(&mut stream).await;
        stream.write_all(&[5, 0]).await.unwrap();
        let req = socks_request(&mut stream).await;
        assert_eq!(req[3], 4);
        assert_eq!(req.len(), 22);
        assert_eq!(&req[20..], &4104u16.to_be_bytes());
        stream
            .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
            .await
            .unwrap();
    });
    within(connector::connect(
        &p,
        &Target::new("[2001:db8::1]", 4104).unwrap(),
    ))
    .await
    .unwrap();
    within(server).await.unwrap();
}

struct Service {
    addr: SocketAddr,
    accepted: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl Drop for Service {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn echo() -> Service {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = accepted.clone();
    let task = tokio::spawn(async move {
        let mut clients = JoinSet::new();
        loop {
            tokio::select! {
                _ = clients.join_next(), if !clients.is_empty() => {},
                result = listener.accept() => {
                    let (mut stream, _) = result.unwrap(); count.fetch_add(1, Ordering::SeqCst);
                    clients.spawn(async move {
                        let mut bytes = [0; 1024];
                        loop { match stream.read(&mut bytes).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => if stream.write_all(&bytes[..n]).await.is_err() { break; },
                        } }
                    });
                },
            }
        }
    });
    Service {
        addr,
        accepted,
        task,
    }
}

async fn http_forward(destination: SocketAddr) -> Service {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = accepted.clone();
    let task = tokio::spawn(async move {
        let mut clients = JoinSet::new();
        loop {
            tokio::select! {
                _ = clients.join_next(), if !clients.is_empty() => {},
                result = listener.accept() => {
                    let (mut stream, _) = result.unwrap(); count.fetch_add(1, Ordering::SeqCst);
                    clients.spawn(async move {
                        http_head(&mut stream).await;
                        let mut second = TcpStream::connect(destination).await.unwrap();
                        stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
                        let _ = tokio::io::copy_bidirectional(&mut stream, &mut second).await;
                    });
                },
            }
        }
    });
    Service {
        addr,
        accepted,
        task,
    }
}

async fn roundtrip(stream: &mut TcpStream, bytes: &[u8]) {
    within(stream.write_all(bytes)).await.unwrap();
    let mut received = vec![0; bytes.len()];
    within(stream.read_exact(&mut received)).await.unwrap();
    assert_eq!(received, bytes);
}

async fn eventually(mut ready: impl FnMut() -> bool) {
    within(async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

async fn closed(stream: &mut TcpStream) {
    let result = within(stream.read(&mut [0; 1])).await;
    assert!(
        matches!(result, Ok(0)) || result.is_err(),
        "connection must close"
    );
}

#[tokio::test]
async fn tunnel_is_a_transparent_fixed_target_and_shutdown_closes_active_streams() {
    let second = echo().await;
    let first = http_forward(second.addr).await;
    let tunnel = Tunnel::bind(hop(first.addr, ProxyKind::Http), target())
        .await
        .unwrap();
    assert_eq!(tunnel.addr().ip(), std::net::Ipv4Addr::LOCALHOST);
    let addr = tunnel.addr();
    let completed = tunnel.closed_signal();
    let mut browser = TcpStream::connect(addr).await.unwrap();
    // These are raw second-layer SOCKS5 greeting/auth/request bytes, not a
    // new request for the local forwarder to interpret or authenticate.
    roundtrip(
        &mut browser,
        b"\x05\x02\x00\x02\x01\x06second\x08password\x05\x01\x00\x03\x03web\x01\xbb",
    )
    .await;
    assert_eq!(first.accepted.load(Ordering::SeqCst), 1);
    assert_eq!(second.accepted.load(Ordering::SeqCst), 1);
    tunnel.shutdown().await;
    assert!(*completed.borrow());
    closed(&mut browser).await;
    // Completion belongs to this listener; a new connection or bind to its
    // old port could instead observe a port reused by a parallel fixture.
}

#[tokio::test]
async fn dropping_the_tunnel_cancels_connections_and_frees_its_listener() {
    let second = echo().await;
    let first = http_forward(second.addr).await;
    let tunnel = Tunnel::bind(hop(first.addr, ProxyKind::Http), target())
        .await
        .unwrap();
    let addr = tunnel.addr();
    let completed = tunnel.closed_signal();
    let mut browser = TcpStream::connect(addr).await.unwrap();
    roundtrip(&mut browser, b"alive").await;
    drop(tunnel);
    closed(&mut browser).await;
    eventually(|| *completed.borrow()).await;
}

#[tokio::test]
async fn three_profile_tunnels_remain_independent_when_one_is_stopped() {
    let second = echo().await;
    let first = http_forward(second.addr).await;
    let a = Tunnel::bind(hop(first.addr, ProxyKind::Http), target())
        .await
        .unwrap();
    let b = Tunnel::bind(hop(first.addr, ProxyKind::Http), target())
        .await
        .unwrap();
    let c = Tunnel::bind(hop(first.addr, ProxyKind::Http), target())
        .await
        .unwrap();
    assert_ne!(a.addr(), b.addr());
    assert_ne!(a.addr(), c.addr());
    assert_ne!(b.addr(), c.addr());
    let mut ca = TcpStream::connect(a.addr()).await.unwrap();
    let mut cb = TcpStream::connect(b.addr()).await.unwrap();
    let mut cc = TcpStream::connect(c.addr()).await.unwrap();
    roundtrip(&mut ca, b"profile-a").await;
    roundtrip(&mut cb, b"profile-b").await;
    roundtrip(&mut cc, b"profile-c").await;
    b.shutdown().await;
    closed(&mut cb).await;
    roundtrip(&mut ca, b"profile-a-still-alive").await;
    roundtrip(&mut cc, b"profile-c-still-alive").await;
    a.shutdown().await;
    c.shutdown().await;
}

#[tokio::test]
async fn a_failed_first_hop_never_connects_directly_to_the_second_hop() {
    let second = echo().await;
    // Keep the failing endpoint owned throughout the exchange. Dropping an
    // unused listener first lets another parallel test (or this tunnel's own
    // listener) take that port, so a later connect no longer tests failure.
    let refusing = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = refusing.local_addr().unwrap();
    let failure = tokio::spawn(async move {
        let (mut stream, _) = refusing.accept().await.unwrap();
        http_head(&mut stream).await;
        stream
            .write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n")
            .await
            .unwrap();
    });
    let tunnel = Tunnel::bind(
        hop(addr, ProxyKind::Http),
        Target::new(second.addr.ip().to_string(), second.addr.port()).unwrap(),
    )
    .await
    .unwrap();
    let mut browser = TcpStream::connect(tunnel.addr()).await.unwrap();
    closed(&mut browser).await;
    eventually(|| tunnel.last_error().is_some()).await;
    assert_eq!(
        tunnel.last_error().unwrap().code,
        "system_proxy_connect_refused"
    );
    assert_eq!(second.accepted.load(Ordering::SeqCst), 0);
    within(failure).await.unwrap();
    tunnel.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_first_hop_publishes_its_typed_error_before_loopback_eof() {
    const ROUNDS: usize = 32;
    let first = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = first.local_addr().unwrap();
    let refusing = tokio::spawn(async move {
        for _ in 0..ROUNDS {
            let (mut socket, _) = first.accept().await.unwrap();
            http_head(&mut socket).await;
            socket
                .write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n")
                .await
                .unwrap();
        }
    });
    for round in 0..ROUNDS {
        let tunnel = Tunnel::bind(hop(addr, ProxyKind::Http), target())
            .await
            .unwrap();
        let mut local = TcpStream::connect(tunnel.addr()).await.unwrap();
        // Ordering is the contract here, not a three-second scheduler budget.
        // Allow the product's twelve-second connect deadline to finish too;
        // a timeout would still fail the required HTTP-refusal code below.
        let closed = tokio::time::timeout(Duration::from_secs(15), local.read(&mut [0; 1]))
            .await
            .unwrap_or_else(|_| {
                panic!("first-hop refusal round {round}: local stream did not close")
            });
        assert!(
            matches!(closed, Ok(0))
                || closed
                    .as_ref()
                    .is_err_and(|error| error.kind() == std::io::ErrorKind::ConnectionReset)
        );
        // A retry/eventually here would hide the race this test guards.
        assert_eq!(
            tunnel.last_error().map(|error| error.code),
            Some("system_proxy_connect_refused"),
            "round {round}"
        );
        tunnel.shutdown().await;
    }
    tokio::time::timeout(Duration::from_secs(15), refusing)
        .await
        .expect("first-hop refusal fixture did not complete all rounds")
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_system_handshake_timeout_publishes_its_typed_error_before_loopback_eof() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let (local, _) = listener.accept().await.unwrap();
    let error = Arc::new(std::sync::Mutex::new(None));
    let published = error.clone();
    let resolver: super::tunnel::SystemResolver = Arc::new(|_| Box::pin(std::future::pending()));
    let worker = tokio::spawn(async move {
        // Leave the local greeting unreadable and expire the total handshake
        // budget immediately. No timer may race against fixture negotiation.
        super::tunnel::system_connect(local, Duration::ZERO, resolver, published)
            .await
            .err()
            .unwrap()
    });
    // Keep the multithreaded EOF/publication race, but distinguish a stalled
    // reader from a stalled worker under a busy full-suite runtime. This is a
    // fixture wait; the system-connect budget above remains zero.
    let closed=tokio::time::timeout(Duration::from_secs(15),client.read(&mut [0;1])).await
        .unwrap_or_else(|_|panic!("system timeout publication: local stream did not close; worker_finished={}, published={:?}",
            worker.is_finished(),error.try_lock().ok().and_then(|error|error.as_ref().map(|error|error.code))));
    assert!(
        matches!(closed, Ok(0))
            || closed
                .as_ref()
                .is_err_and(|error| error.kind() == std::io::ErrorKind::ConnectionReset)
    );
    assert_eq!(
        error.lock().unwrap().as_ref().map(|error| error.code),
        Some("system_proxy_timeout")
    );
    let completed = tokio::time::timeout(Duration::from_secs(15), worker)
        .await
        .expect("system timeout publication: worker did not finish")
        .expect("system timeout publication: worker panicked");
    assert_eq!(completed.code, "system_proxy_timeout");
}

#[tokio::test]
async fn quota_counts_pending_handshakes_and_is_released_after_a_flow_ends() {
    async fn at<T>(stage: &str, future: impl Future<Output = T>) -> T {
        tokio::time::timeout(SHORT, future)
            .await
            .unwrap_or_else(|_| panic!("quota test deadline: {stage}"))
    }

    let first = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tunnel = Tunnel::bind_with_limits(
        hop(first.local_addr().unwrap(), ProxyKind::Http),
        target(),
        connector::CONNECT_TIMEOUT,
        Duration::from_secs(300), // Product idle default; not part of this invariant.
        1,
    )
    .await
    .unwrap();
    let mut a = at("connect pending A", TcpStream::connect(tunnel.addr()))
        .await
        .expect("connect pending A");
    let (mut first_a, _) = at("accept pending A", first.accept())
        .await
        .expect("accept pending A");
    at("read A CONNECT without replying", http_head(&mut first_a)).await;
    // No 200 response: A is still in the system-proxy handshake and must
    // already own the only reservation, before any relay task can run.
    assert_eq!(tunnel.active_connections(), 1, "reserve pending A");
    let mut b = at("connect excess B", TcpStream::connect(tunnel.addr()))
        .await
        .expect("connect excess B");
    let rejected = at("reject excess B during A handshake", b.read(&mut [0; 1])).await;
    assert!(
        matches!(rejected, Ok(0)) || rejected.is_err(),
        "excess B must close during A handshake"
    );
    assert_eq!(tunnel.active_connections(), 1, "B must not own a slot");

    // Closing the owned first-hop socket gives the pending connector an
    // explicit EOF. No multi-hop relay half-close or idle timer is involved.
    drop(first_a);
    let ended = at("close original A after first-hop EOF", a.read(&mut [0; 1])).await;
    assert!(
        matches!(ended, Ok(0)) || ended.is_err(),
        "original A must close"
    );
    at("return A reservation", async {
        while tunnel.active_connections() != 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;

    let mut c = at("connect replacement C", TcpStream::connect(tunnel.addr()))
        .await
        .expect("connect replacement C");
    let (mut first_c, _) = at("accept replacement C", first.accept())
        .await
        .expect("accept replacement C");
    at("read C CONNECT", http_head(&mut first_c)).await;
    at(
        "finish C CONNECT",
        first_c.write_all(b"HTTP/1.1 200 OK\r\n\r\n"),
    )
    .await
    .expect("finish C CONNECT");
    at("send C payload", c.write_all(b"three"))
        .await
        .expect("send C payload");
    let mut payload = [0; 5];
    at(
        "receive C payload at first hop",
        first_c.read_exact(&mut payload),
    )
    .await
    .expect("receive C payload at first hop");
    assert_eq!(&payload, b"three");
    at("echo C payload", first_c.write_all(&payload))
        .await
        .expect("echo C payload");
    let mut echoed = [0; 5];
    at("receive C echo", c.read_exact(&mut echoed))
        .await
        .expect("receive C echo");
    assert_eq!(&echoed, b"three");
    assert_eq!(tunnel.active_connections(), 1, "C reused the reservation");
    tunnel.shutdown().await;
}

#[tokio::test]
async fn flow_idle_timeout_is_reset_by_traffic_in_either_direction() {
    let second = echo().await;
    let first = http_forward(second.addr).await;
    let idle = Duration::from_millis(180);
    let tunnel =
        Tunnel::bind_with_limits(hop(first.addr, ProxyKind::Http), target(), SHORT, idle, 3)
            .await
            .unwrap();
    let mut browser = TcpStream::connect(tunnel.addr()).await.unwrap();
    for _ in 0..6 {
        roundtrip(&mut browser, b"active").await;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    closed(&mut browser).await;
    eventually(|| tunnel.last_error().is_some()).await;
    assert_eq!(
        tunnel.last_error().unwrap().code,
        "proxy_chain_idle_timeout"
    );
    eventually(|| tunnel.active_connections() == 0).await;
    tunnel.shutdown().await;
}

#[tokio::test]
async fn shutdown_cancels_a_pending_first_hop_handshake() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tunnel = Tunnel::bind(
        hop(listener.local_addr().unwrap(), ProxyKind::Socks5),
        target(),
    )
    .await
    .unwrap();
    let mut browser = TcpStream::connect(tunnel.addr()).await.unwrap();
    let (mut first, _) = within(listener.accept()).await.unwrap();
    socks_greeting(&mut first).await;
    tunnel.shutdown().await;
    closed(&mut browser).await;
    closed(&mut first).await;
}

#[tokio::test]
async fn finishing_probe_flows_cancels_a_pending_handshake_and_keeps_the_listener() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tunnel = Tunnel::bind(
        hop(listener.local_addr().unwrap(), ProxyKind::Http),
        target(),
    )
    .await
    .unwrap();
    let addr = tunnel.addr();
    let mut probe = TcpStream::connect(addr).await.unwrap();
    let (mut pending, _) = within(listener.accept()).await.unwrap();
    assert!(within(http_head(&mut pending))
        .await
        .starts_with(b"CONNECT "));
    assert_eq!(tunnel.active_connections(), 1);

    within(tunnel.finish_probe_flows()).await.unwrap();
    assert_eq!(tunnel.active_connections(), 0);
    assert!(
        !*tunnel.closed_signal().borrow(),
        "probe cleanup must keep the listener alive"
    );
    closed(&mut probe).await;
    closed(&mut pending).await;

    let mut browser = TcpStream::connect(addr).await.unwrap();
    let (mut first, _) = within(listener.accept()).await.unwrap();
    within(http_head(&mut first)).await;
    first
        .write_all(b"HTTP/1.1 200 Connected\r\n\r\n")
        .await
        .unwrap();
    browser.write_all(b"after-probe").await.unwrap();
    let mut payload = [0; 11];
    within(first.read_exact(&mut payload)).await.unwrap();
    assert_eq!(&payload, b"after-probe");
    first.write_all(&payload).await.unwrap();
    within(browser.read_exact(&mut payload)).await.unwrap();
    assert_eq!(&payload, b"after-probe");
    assert_eq!(tunnel.active_connections(), 1);
    tunnel.shutdown().await;
}

#[tokio::test]
async fn a_shared_tunnel_is_fully_closed_before_close_and_wait_returns() {
    let second = echo().await;
    let first = http_forward(second.addr).await;
    let tunnel = std::sync::Arc::new(
        Tunnel::bind(hop(first.addr, ProxyKind::Http), target())
            .await
            .unwrap(),
    );
    let addr = tunnel.addr();
    let completed = tunnel.closed_signal();
    let mut browser = TcpStream::connect(addr).await.unwrap();
    roundtrip(&mut browser, b"profile-is-still-running").await;
    let tracker_copy = tunnel.clone();
    within(tracker_copy.close_and_wait()).await.unwrap();
    assert!(*completed.borrow());
    assert_eq!(tunnel.active_connections(), 0);
    closed(&mut browser).await;
    // An exit path and a tracker monitor may both request closure.
    within(tunnel.close_and_wait()).await.unwrap();
}

#[tokio::test]
async fn a_greeting_timeout_keeps_its_type_under_the_probe_context() {
    let first = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tunnel = Tunnel::bind(hop(first.local_addr().unwrap(), ProxyKind::Http), target())
        .await
        .unwrap();
    let elapsed = tokio::time::timeout(Duration::from_millis(1), std::future::pending::<()>())
        .await
        .unwrap_err();
    let cause = anyhow::Error::new(elapsed)
        .context("the proxy accepted the connection but never greeted us");
    assert_eq!(
        super::profile_failure(&tunnel, &cause).code,
        "proxy_chain_profile_timeout"
    );
    tunnel.shutdown().await;
}

#[tokio::test]
async fn handshake_closed_probe_preserves_non_stream_closed_tunnel_errors() {
    let first_refuse = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let first_addr = first_refuse.local_addr().unwrap();
    let _first_task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = first_refuse.accept().await {
            let _ = http_head(&mut stream).await;
            let _ = stream
                .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                .await;
        }
    });
    let tunnel = Tunnel::bind(hop(first_addr, ProxyKind::Http), target())
        .await
        .unwrap();
    let mut browser = TcpStream::connect(tunnel.addr()).await.unwrap();
    let mut buf = [0u8; 4];
    let _ = tokio::time::timeout(Duration::from_secs(15), browser.read(&mut buf))
        .await
        .expect("first-hop refusal close deadline");
    drop(browser);
    // Give tunnel worker a moment to record the first-hop refusal in last_error.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let cause = anyhow::Error::new(crate::space::proxy::ProxyHandshakeClosedError::Socks5);
    assert_eq!(
        super::profile_failure(&tunnel, &cause).code,
        "system_proxy_connect_refused"
    );
    tunnel.shutdown().await;

    // Also check single-hop dial refusal stored in tunnel.last_error.
    let closed_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_addr = closed_listener.local_addr().unwrap();
    drop(closed_listener);
    let assigned_tunnel = Tunnel::bind_assigned(Target::new(&dead_addr.ip().to_string(), dead_addr.port()).unwrap(), None)
        .await
        .unwrap();
    let mut browser2 = TcpStream::connect(assigned_tunnel.addr()).await.unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(15), browser2.read(&mut buf))
        .await
        .expect("assigned tunnel close deadline");
    drop(browser2);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        super::profile_failure(&assigned_tunnel, &cause).code,
        "proxy_chain_assigned_proxy_failed"
    );
    assigned_tunnel.shutdown().await;
}

#[tokio::test]
async fn happy_eyeballs_tcp_races_past_unreachable_first_candidate() {
    // Deterministic loopback + simulated blackhole test (immune to host TUN):
    // candidate 0 hangs for 3s, candidate 1 connects in 15ms; Happy Eyeballs
    // must launch candidate 1 at 200ms and finish well under 900ms.
    let slow: SocketAddr = "127.0.0.1:1".parse().unwrap();
    let fast: SocketAddr = "[::1]:2".parse().unwrap();
    let started = std::time::Instant::now();
    let winner = connector::happy_eyeballs_dial(&[slow, fast], Duration::from_secs(3), |addr| async move {
        if addr.is_ipv4() {
            tokio::time::sleep(Duration::from_secs(3)).await;
        } else {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        Ok(addr)
    })
    .await
    .expect("happy eyeballs must connect to the healthy second candidate");
    let elapsed = started.elapsed();
    assert_eq!(winner, fast);
    assert!(
        elapsed >= Duration::from_millis(180) && elapsed < Duration::from_millis(900),
        "happy eyeballs took {elapsed:?}, expected ~215ms stagger past stalled candidate"
    );

    // Also verify real loopback TcpStream dial past a closed port succeeds fast.
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_addr = closed.local_addr().unwrap();
    drop(closed);
    let live = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let live_addr = live.local_addr().unwrap();
    let accept_task = tokio::spawn(async move {
        let _ = live.accept().await;
    });
    let stream = connector::happy_eyeballs_tcp(&[dead_addr, live_addr], Duration::from_secs(3))
        .await
        .expect("happy eyeballs must connect to live loopback listener");
    assert_eq!(stream.peer_addr().unwrap(), live_addr);
    drop(stream);
    let _ = accept_task.await;
}
