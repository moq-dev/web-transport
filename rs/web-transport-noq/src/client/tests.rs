use super::*;
use noq as backend;

fn client() -> Client {
    ClientBuilder::new()
        .dangerous()
        .with_no_certificate_verification()
        .unwrap()
}

/// Noq exposes these settings only through Debug.
pub(crate) fn assert_transport(config: &impl std::fmt::Debug, expected: &noq::TransportConfig) {
    let expected = format!("{expected:?}");
    let config = format!("{config:?}");
    assert!(config.contains(&expected), "{config}");
}

/// A caller's configuration, whose receive window is not our default.
pub(crate) fn custom_transport() -> noq::TransportConfig {
    let mut transport = noq::TransportConfig::default();
    transport
        .receive_window(4_194_304u32.into())
        .keep_alive_interval(Some(std::time::Duration::from_secs(3)));
    transport
}

#[test]
fn builder_transport_reaches_the_config() {
    let mut expected = noq::TransportConfig::default();
    expected.receive_window(DEFAULT_RECEIVE_WINDOW.into());
    assert_transport(&client().config, &expected);

    for transport_first in [false, true] {
        let (transport, low_latency) = (custom_transport(), CongestionControl::LowLatency);
        let builder = if transport_first {
            ClientBuilder::new()
                .with_transport_config(transport)
                .with_congestion_control(low_latency)
        } else {
            ClientBuilder::new()
                .with_congestion_control(low_latency)
                .with_transport_config(transport)
        };
        let client = builder
            .clone()
            .dangerous()
            .with_no_certificate_verification()
            .unwrap();
        assert_transport(&client.config, &custom_transport());
    }
}

fn bound(client: &Client) -> Vec<SocketAddr> {
    client
        .endpoints
        .lock()
        .unwrap()
        .endpoints()
        .map(|endpoint| endpoint.local_addr().unwrap())
        .collect()
}

fn close(client: &Client, code: backend::VarInt, reason: &[u8]) {
    for endpoint in client.endpoints.lock().unwrap().endpoints() {
        endpoint.close(code, reason);
    }
}

async fn wait_idle(client: &Client) {
    let endpoints: Vec<_> = client
        .endpoints
        .lock()
        .unwrap()
        .endpoints()
        .cloned()
        .collect();
    futures::future::join_all(endpoints.iter().map(backend::Endpoint::wait_idle)).await;
}

fn url(remote: SocketAddr) -> url::Url {
    url::Url::parse(&format!("https://{remote}/")).unwrap()
}

#[test]
fn construction_needs_no_runtime_or_socket() {
    assert!(bound(&client()).is_empty());
}

#[test]
fn ipv6_socket_is_v6_only() {
    let socket = bind_socket("[::]:0".parse().unwrap()).unwrap();
    assert!(socket2::SockRef::from(&socket).only_v6().unwrap());
}

#[tokio::test]
async fn default_ipv4_socket() {
    let client = client();
    let connect = client.connect(url("127.0.0.1:443".parse().unwrap()));
    tokio::pin!(connect);
    assert!(futures::poll!(&mut connect).is_pending());
    assert!(bound(&client)[0].is_ipv4());
    close(&client, 0u32.into(), b"");
    assert!(connect.await.is_err());
    wait_idle(&client).await;
}

#[test]
fn missing_runtime_is_a_connect_error_and_allows_later_connections() {
    // Poll an IP-literal connect without a runtime. Construction succeeds,
    // while the lazy endpoint reports its setup error instead of panicking.
    let client = client();
    let error = futures::executor::block_on(client.connect(url("127.0.0.1:443".parse().unwrap())))
        .unwrap_err();
    assert!(matches!(error, ClientError::IoError(_)));
    assert!(bound(&client).is_empty());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut server = server("127.0.0.1:0".parse().unwrap());
        let remote = server.local_addr().unwrap();
        let (_session, _peer) = pair(&client, &mut server, remote).await;
        close(&client, 0u32.into(), b"");
        wait_idle(&client).await;
    });
}

#[tokio::test]
async fn caller_endpoint_keeps_its_address_and_remote_handling() {
    let endpoint = backend::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = endpoint.local_addr().unwrap();
    let client = Client::new(endpoint, client().config);
    let error = client
        .connect(url("[::ffff:127.0.0.1]:443".parse().unwrap()))
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        ClientError::NoqError(backend::ConnectError::InvalidRemoteAddress(_))
    ));
    assert_eq!(bound(&client), vec![addr]);
    close(&client, 0u32.into(), b"");
    wait_idle(&client).await;
}

fn server(addr: SocketAddr) -> crate::Server {
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    crate::ServerBuilder::new()
        .with_addr(addr)
        .with_certificate(
            vec![cert.cert.der().clone()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into(),
        )
        .unwrap()
}

async fn pair(
    client: &Client,
    server: &mut crate::Server,
    remote: SocketAddr,
) -> (Session, Session) {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let (client, server) = tokio::join!(client.connect(url(remote)), async {
            server.accept().await.unwrap().ok().await.unwrap()
        },);
        (client.unwrap(), server)
    })
    .await
    .expect("loopback connection timed out")
}

#[tokio::test]
async fn families_mapped_addresses_and_clones_share_endpoints() {
    let client = client();
    let clone = client.clone();
    let mut ipv4 = server("127.0.0.1:0".parse().unwrap());
    let mut ipv6 = server("[::1]:0".parse().unwrap());
    let addr4 = ipv4.local_addr().unwrap();
    let addr6 = ipv6.local_addr().unwrap();
    let (session4, peer4) = pair(&client, &mut ipv4, addr4).await;
    let first = bound(&client);
    assert_eq!(first.len(), 1);
    assert!(first[0].is_ipv4());
    let (session6, peer6) = pair(&clone, &mut ipv6, addr6).await;
    let both = bound(&client);
    assert_eq!(both.len(), 2);
    assert!(both[1].is_ipv6());
    assert_eq!(both[0], first[0]);
    let mapped = SocketAddr::new(
        std::net::Ipv4Addr::LOCALHOST.to_ipv6_mapped().into(),
        addr4.port(),
    );
    let (session_mapped, peer_mapped) = pair(&clone, &mut ipv4, mapped).await;
    assert!(session_mapped
        .path(noq::PathId::ZERO)
        .unwrap()
        .remote_address()
        .unwrap()
        .is_ipv4());
    assert_eq!(
        peer4
            .path(noq::PathId::ZERO)
            .unwrap()
            .remote_address()
            .unwrap(),
        peer_mapped
            .path(noq::PathId::ZERO)
            .unwrap()
            .remote_address()
            .unwrap()
    );
    assert_eq!(bound(&clone), both);

    close(&client, 42u32.into(), b"all endpoints");
    for session in [&session4, &session6, &session_mapped] {
        let error = backend::Connection::closed(session).await;
        assert!(
            matches!(error, backend::ConnectionError::LocallyClosed),
            "{error:?}"
        );
    }
    for peer in [&peer4, &peer6, &peer_mapped] {
        backend::Connection::closed(peer).await;
    }
    wait_idle(&client).await;
    assert!(client
        .endpoints
        .lock()
        .unwrap()
        .endpoints()
        .all(|endpoint| endpoint.open_connections() == 0));
    drop((session4, session6, session_mapped));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn simultaneous_first_connections_share_one_socket() {
    let client = client();
    let clone = client.clone();
    let mut server = server("127.0.0.1:0".parse().unwrap());
    let remote = server.local_addr().unwrap();
    let (first, second, peers) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(
            client.connect(url(remote)),
            clone.connect(url(remote)),
            async {
                let first = server.accept().await.unwrap().ok().await.unwrap();
                let second = server.accept().await.unwrap().ok().await.unwrap();
                (first, second)
            }
        )
    })
    .await
    .expect("concurrent loopback connections timed out");
    let first = first.unwrap();
    let second = second.unwrap();
    assert_eq!(bound(&client).len(), 1);
    assert_eq!(
        peers
            .0
            .path(noq::PathId::ZERO)
            .unwrap()
            .remote_address()
            .unwrap(),
        peers
            .1
            .path(noq::PathId::ZERO)
            .unwrap()
            .remote_address()
            .unwrap()
    );
    close(&client, 0u32.into(), b"");
    wait_idle(&client).await;
    drop((first, second, peers));
}

#[tokio::test]
async fn dropping_native_client_keeps_returned_session_usable() {
    let client = client();
    let mut server = server("127.0.0.1:0".parse().unwrap());
    let remote = server.local_addr().unwrap();
    let (session, peer) = pair(&client, &mut server, remote).await;
    drop(client);
    session
        .send_datagram(bytes::Bytes::from_static(b"still open"))
        .unwrap();
    let received = tokio::time::timeout(std::time::Duration::from_secs(10), peer.read_datagram())
        .await
        .expect("datagram after client drop timed out")
        .unwrap();
    assert_eq!(received.as_ref(), b"still open");
    server.close(0u32.into(), b"");
    backend::Connection::closed(&session).await;
    server.wait_idle().await;
}

#[test]
fn construction_runtime_survives_first_connect_on_transient_runtime() {
    let owner = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let client = {
        let _guard = owner.enter();
        client()
    };
    let transient = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    transient.block_on(async {
        for addr in ["127.0.0.1:443", "[::1]:443"] {
            let connect = client.connect(url(addr.parse().unwrap()));
            tokio::pin!(connect);
            assert!(futures::poll!(&mut connect).is_pending());
        }
    });
    drop(transient);
    owner.block_on(async {
        let mut ipv4 = server("127.0.0.1:0".parse().unwrap());
        let mut ipv6 = server("[::1]:0".parse().unwrap());
        for server in [&mut ipv4, &mut ipv6] {
            let remote = server.local_addr().unwrap();
            let (session, peer) = pair(&client, server, remote).await;
            session
                .send_datagram(bytes::Bytes::from_static(b"owner runtime"))
                .unwrap();
            assert_eq!(
                peer.read_datagram().await.unwrap().as_ref(),
                b"owner runtime"
            );
        }
        close(&client, 0u32.into(), b"");
        wait_idle(&client).await;
    });
}
