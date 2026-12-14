//! HTTP/3 fixture for the matching Quinn and Noq builders.

use std::net::Ipv4Addr;

use anyhow::{Context as _, Result};
use rcgen::{CertifiedKey, KeyPair};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use web_transport_proto::ConnectRequest;

use crate::backend::{ClientBuilder, ServerBuilder, Session};

/// A client and server session, already connected.
pub async fn pair() -> Result<(Session, Session)> {
    let CertifiedKey { cert, signing_key } =
        rcgen::generate_simple_self_signed(vec!["localhost".into(), "127.0.0.1".into()])?;
    let chain = vec![cert.der().clone()];
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(KeyPair::serialize_der(
        &signing_key,
    )));

    let mut server = ServerBuilder::new()
        .with_addr((Ipv4Addr::LOCALHOST, 0).into())
        .with_certificate(chain.clone(), key)?;

    let addr = server.local_addr()?;

    let server_task = tokio::spawn(async move {
        let request = server.accept().await.context("no connection")?;
        let session = request.ok().await?;
        anyhow::Ok(session)
    });

    let url: url::Url = format!("https://127.0.0.1:{}/", addr.port()).parse()?;
    let client = ClientBuilder::new().with_server_certificates(chain)?;
    let client = client.connect(ConnectRequest::new(url)).await?;

    let server = server_task.await??;
    Ok((client, server))
}
