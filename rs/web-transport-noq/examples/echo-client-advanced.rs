use std::{path, sync::Arc};

use anyhow::Context;
use clap::Parser;
use rustls::pki_types::{pem::PemObject, CertificateDer};
use url::Url;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    #[arg(short, long, default_value = "https://localhost:4443")]
    url: Url,

    /// Accept the certificates at this path, encoded as PEM.
    #[arg(long)]
    tls_cert: path::PathBuf,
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

    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(chain);

    // Standard noq setup, accepting only the given certificate.
    // You should use system roots in production.
    let mut config =
        rustls::ClientConfig::builder_with_provider(web_transport_noq::crypto::default_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_root_certificates(roots)
            .with_no_client_auth();
    config.alpn_protocols = vec![web_transport_noq::ALPN.as_bytes().to_vec()]; // this one is important

    let config: noq::crypto::rustls::QuicClientConfig = config.try_into()?;
    let config = noq::ClientConfig::new(Arc::new(config));

    let client = noq::Endpoint::new(
        web_transport_noq::crypto::endpoint_config()?,
        None,
        bind("[::]:0".parse()?)?,
        Arc::new(noq::TokioRuntime),
    )?;
    let client = web_transport_noq::Client::new(client, config);

    // Connect to the given URL.
    tracing::info!(host = ?args.url.host_str(), path = args.url.path(), "connecting");
    let session = client.connect(args.url).await?;

    tracing::info!("connected");

    // Create a bidirectional stream.
    let (mut send, mut recv) = session.open_bi().await?;

    tracing::info!("created stream");

    // Send a message.
    let msg = "hello world".to_string();
    send.write_all(msg.as_bytes()).await?;
    tracing::info!(%msg, "sent");

    // Shut down the send stream.
    send.finish()?;

    // Read back the message.
    let msg = recv.read_to_end(1024).await?;
    tracing::info!(msg = %String::from_utf8_lossy(&msg), "recv");

    Ok(())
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
