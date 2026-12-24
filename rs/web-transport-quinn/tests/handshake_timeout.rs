use std::{net::Ipv4Addr, sync::Arc};

use anyhow::Result;
use rustls::pki_types::CertificateDer;
use web_transport_quinn::{self as backend, quinn as quic};

#[path = "../../tests/handshake_timeout.rs"]
mod handshake_timeout;

/// A client endpoint that trusts `chain` and speaks HTTP/3 only as far as the test does.
fn raw_endpoint(chain: Vec<CertificateDer<'static>>) -> Result<quic::Endpoint> {
    let mut roots = rustls::RootCertStore::empty();
    for cert in chain {
        roots.add(cert)?;
    }
    let mut tls = rustls::ClientConfig::builder_with_provider(backend::crypto::default_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![backend::ALPN.as_bytes().to_vec()];
    let tls = web_transport_quinn::crypto::QuicClientConfig::try_from(tls)?;

    let mut endpoint = quic::Endpoint::new(
        backend::crypto::endpoint_config()?,
        None,
        std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?,
        Arc::new(quic::TokioRuntime),
    )?;
    endpoint.set_default_client_config(quic::ClientConfig::new(Arc::new(tls)));
    Ok(endpoint)
}
