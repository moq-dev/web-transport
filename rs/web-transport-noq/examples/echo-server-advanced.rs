use std::{path, sync::Arc};

use anyhow::Context;

use clap::Parser;
use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use web_transport_noq::Session;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    #[arg(short, long, default_value = "[::]:4443")]
    addr: std::net::SocketAddr,

    /// Use the certificates at this path, encoded as PEM.
    #[arg(long)]
    pub tls_cert: path::PathBuf,

    /// Use the private key at this path, encoded as PEM.
    #[arg(long)]
    pub tls_key: path::PathBuf,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Enable info logging.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();

    // Read the PEM certificate chain
    let chain: Vec<CertificateDer> = CertificateDer::pem_file_iter(args.tls_cert)
        .context("failed to open cert file")?
        .collect::<Result<_, _>>()
        .context("failed to load certs")?;

    anyhow::ensure!(!chain.is_empty(), "could not find certificate");

    // Read the PEM private key
    let key = PrivateKeyDer::from_pem_file(args.tls_key).context("failed to load private key")?;

    // Standard Noq setup
    let mut config =
        rustls::ServerConfig::builder_with_provider(web_transport_noq::crypto::default_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(chain, key)?;

    config.max_early_data_size = u32::MAX;
    config.alpn_protocols = vec![web_transport_noq::ALPN.as_bytes().to_vec()]; // this one is important

    let config: noq::crypto::rustls::QuicServerConfig = config.try_into()?;
    let config = web_transport_noq::crypto::server_config(Arc::new(config))?;

    tracing::info!(addr = %args.addr, "listening");

    let server = noq::Endpoint::new(
        web_transport_noq::crypto::endpoint_config()?,
        Some(config),
        bind(args.addr)?,
        Arc::new(noq::TokioRuntime),
    )?;

    // Accept new connections.
    while let Some(conn) = server.accept().await {
        tokio::spawn(async move {
            let err = run_conn(conn).await;
            if let Err(err) = err {
                tracing::error!(?err, "connection failed")
            }
        });
    }

    Ok(())
}

async fn run_conn(conn: noq::Incoming) -> anyhow::Result<()> {
    tracing::info!("received new QUIC connection");

    // Wait for the QUIC handshake to complete.
    let conn = conn.await.context("failed to accept connection")?;
    tracing::info!("established QUIC connection");

    // Perform the WebTransport handshake.
    let request = web_transport_noq::Request::accept(conn).await?;
    // The Debug output redacts credentials, such as the query and header values.
    tracing::info!(request = ?*request, "received WebTransport request");

    // Accept the session.
    let session = request.ok().await.context("failed to accept session")?;

    tracing::info!("accepted session");

    // Run the session
    if let Err(err) = run_session(session).await {
        tracing::info!(?err, "closing session");
    }

    Ok(())
}

async fn run_session(session: Session) -> anyhow::Result<()> {
    loop {
        // Wait for a bidirectional stream or datagram.
        tokio::select! {
            res = session.accept_bi() => {
                let (mut send, mut recv) = res?;
                tracing::info!("accepted stream");

                // Read the message and echo it back.
                let msg = recv.read_to_end(1024).await?;
                tracing::info!(msg = %String::from_utf8_lossy(&msg), "recv");

                send.write_all(&msg).await?;
                tracing::info!(msg = %String::from_utf8_lossy(&msg), "send");
            },
            res = session.read_datagram() => {
                let msg = res?;
                tracing::info!("accepted datagram");
                tracing::info!(msg = %String::from_utf8_lossy(&msg), "recv");

                session.send_datagram(msg.clone())?;
                tracing::info!(msg = %String::from_utf8_lossy(&msg), "send");
            },
        };

        tracing::info!("echo successful");
    }
}

/// Binds a UDP socket that also accepts IPv4 when `addr` is IPv6, as Noq's
/// `Endpoint::client` and `Endpoint::server` do.
fn bind(addr: std::net::SocketAddr) -> std::io::Result<std::net::UdpSocket> {
    let socket = socket2::Socket::new(
        socket2::Domain::for_address(addr),
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    if addr.is_ipv6() {
        socket.set_only_v6(false)?;
    }
    socket.bind(&addr.into())?;
    Ok(socket.into())
}
