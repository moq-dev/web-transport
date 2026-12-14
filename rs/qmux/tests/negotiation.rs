//! In-band application-protocol negotiation over byte-stream transports
//! (the `application_protocols` QMux transport parameter).

#![cfg(any(feature = "tcp", feature = "uds"))]

use qmux::Version;
use web_transport_trait::Session as _;

#[cfg(feature = "tcp")]
mod tcp {
    use super::*;
    use qmux::Error;
    use tokio::net::TcpListener;

    /// Server preference wins, and both sides agree on the result.
    #[tokio::test]
    async fn negotiates_shared_protocol() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            // Server prefers moq-lite-03, but only moq-lite-04 is shared.
            qmux::tcp::Config::new(Version::QMux01)
                .protocols(["moq-lite-03", "moq-lite-04"])
                .accept(sock)
                .await
                .unwrap()
        });

        let client = qmux::tcp::Config::new(Version::QMux01)
            .protocols(["moq-lite-04", "moq-lite-05"])
            .connect(addr)
            .await
            .unwrap();
        let server = server.await.unwrap();

        assert_eq!(client.protocol(), Some("moq-lite-04"));
        assert_eq!(server.protocol(), Some("moq-lite-04"));
    }

    /// No shared protocol resolves to `None` on both sides (not an error).
    #[tokio::test]
    async fn no_overlap_resolves_to_none() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            qmux::tcp::Config::new(Version::QMux01)
                .protocols(["moq-lite-99"])
                .accept(sock)
                .await
                .unwrap()
        });

        let client = qmux::tcp::Config::new(Version::QMux01)
            .protocols(["moq-lite-04"])
            .connect(addr)
            .await
            .unwrap();
        let server = server.await.unwrap();

        assert_eq!(client.protocol(), None);
        assert_eq!(server.protocol(), None);
    }

    /// Neither side advertises protocols: no parameter on the wire, both `None`.
    #[tokio::test]
    async fn both_without_protocols() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            qmux::tcp::Config::new(Version::QMux01)
                .accept(sock)
                .await
                .unwrap()
        });

        let client = qmux::tcp::Config::new(Version::QMux01)
            .connect(addr)
            .await
            .unwrap();
        let server = server.await.unwrap();

        assert_eq!(client.protocol(), None);
        assert_eq!(server.protocol(), None);
    }

    /// Receiving the parameter while not negotiating is a fatal protocol error.
    /// Here the client advertises protocols but the server never opted in.
    #[tokio::test]
    async fn unexpected_protocols_is_fatal() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            // The client's unexpected `application_protocols` param fails the
            // handshake, so establishment (awaited inside `accept`) returns it.
            match qmux::tcp::Config::new(Version::QMux01).accept(sock).await {
                Err(e) => e,
                Ok(_) => panic!("expected establishment to fail"),
            }
        });

        // Keep the client alive so its parameters actually reach the server.
        let _client = qmux::tcp::Config::new(Version::QMux01)
            .protocols(["moq-lite-04"])
            .connect(addr)
            .await
            .unwrap();
        let err = server.await.unwrap();

        assert!(matches!(err, Error::UnexpectedProtocols), "got {err:?}");
    }

    /// A peer that completes the TCP handshake but never sends its transport
    /// parameters fails establishment with `HandshakeTimeout` instead of hanging.
    #[tokio::test]
    async fn handshake_timeout_fires() {
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        // Accept the connection but never speak QMux, holding the socket open so
        // the client can't short-circuit on an EOF — it must hit the timeout.
        let server = tokio::spawn(async move {
            let (_sock, _) = listener.accept().await.unwrap();
            std::future::pending::<()>().await;
        });

        // Real time over real TCP: paused time would auto-advance past the
        // timeout while loopback I/O is still in flight. The outer bound turns a
        // deadline that never fires into a failure rather than a hang.
        let result = tokio::time::timeout(
            Duration::from_secs(10),
            qmux::tcp::Config::new(Version::QMux01)
                .handshake_timeout(Duration::from_millis(100))
                .connect(addr),
        )
        .await
        .expect("handshake deadline never fired");

        match result {
            Err(Error::HandshakeTimeout) => {}
            Err(other) => panic!("expected HandshakeTimeout, got {other:?}"),
            Ok(_) => panic!("expected HandshakeTimeout, got an established session"),
        }
        server.abort();
    }

    /// Advertised protocol names are validated before the session starts.
    #[tokio::test]
    async fn rejects_invalid_protocol_name() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        // A space isn't a valid protocol token, so this fails during connect
        // (after the TCP handshake, before any QMux frames are exchanged).
        // `Session` isn't `Debug`, so match rather than `unwrap_err`.
        match qmux::tcp::Config::new(Version::QMux01)
            .protocols(["bad name"])
            .connect(addr)
            .await
        {
            Err(Error::InvalidProtocol(_)) => {}
            Err(other) => panic!("wrong error: {other:?}"),
            Ok(_) => panic!("expected InvalidProtocol error"),
        }
    }
}

#[cfg(all(unix, feature = "uds"))]
mod uds {
    use super::*;
    use tokio::net::UnixListener;

    #[tokio::test]
    async fn negotiates_shared_protocol() {
        let path = std::env::temp_dir().join(format!("qmux-uds-{}.sock", std::process::id()));
        // Best-effort cleanup of a stale socket from a previous crashed run.
        let _ = std::fs::remove_file(&path);

        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            qmux::uds::Config::new(Version::QMux01)
                .protocols(["moq-lite-04"])
                .accept(sock)
                .await
                .unwrap()
        });

        let client = qmux::uds::Config::new(Version::QMux01)
            .protocols(["moq-lite-04", "moq-lite-03"])
            .connect(&path)
            .await
            .unwrap();
        let server = server.await.unwrap();

        assert_eq!(client.protocol(), Some("moq-lite-04"));
        assert_eq!(server.protocol(), Some("moq-lite-04"));

        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(feature = "tcp")]
#[tokio::test]
async fn tcp_rejects_legacy_framing() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = qmux::tcp::Config::new(Version::WebTransport);
    let (client, server) = tokio::join!(
        config.clone().connect(listener.local_addr().unwrap()),
        async { config.accept(listener.accept().await.unwrap().0).await },
    );
    for result in [client, server] {
        assert!(
            matches!(result, Err(qmux::Error::InvalidProtocol(name)) if name == "webtransport")
        );
    }
}

#[cfg(all(unix, feature = "uds"))]
#[tokio::test]
async fn uds_rejects_legacy_framing() {
    let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
    let result = qmux::uds::Config::new(Version::WebTransport)
        .accept(socket)
        .await;
    assert!(matches!(result, Err(qmux::Error::InvalidProtocol(name)) if name == "webtransport"));
}

#[cfg(any(feature = "tcp", all(unix, feature = "uds")))]
#[test]
fn byte_stream_rejects_legacy_before_spawning_reader() {
    let (stream, _peer) = tokio::io::duplex(1024);
    let result = qmux::transport::Stream::new(stream, Version::WebTransport, 0);
    assert!(matches!(result, Err(qmux::Error::InvalidProtocol(name)) if name == "webtransport"));
}
