use iroh::{
    Endpoint,
    endpoint::{ConnectionError, presets},
};
use web_transport_iroh::{ALPN_H3, Client, H3Request, SessionError};
use web_transport_trait::Error;

#[path = "../../web-transport-trait/tests/conformance/mod.rs"]
mod conformance;

#[tokio::test]
async fn async_conformance() -> anyhow::Result<()> {
    let client = Client::new(
        Endpoint::builder(presets::Empty)
            .crypto_provider(web_transport_iroh::crypto::default_provider())
            .bind()
            .await?,
    );
    let server = Endpoint::builder(presets::Empty)
        .crypto_provider(web_transport_iroh::crypto::default_provider())
        .alpns(vec![ALPN_H3.as_bytes().to_vec()])
        .bind()
        .await?;
    let url = format!("https://{}/", server.id()).parse()?;
    let (outgoing, incoming) = tokio::join!(client.connect_h3(server.addr(), url), async {
        let conn = server.accept().await.unwrap().await.unwrap();
        H3Request::accept(conn).await.unwrap().ok().await.unwrap()
    });

    conformance::check((outgoing?, incoming), |err| {
        // Iroh sends a mapped QUIC application close. Only a CONNECT capsule
        // (or clean CONNECT FIN) populates the WebTransport session error.
        assert_eq!(err.session_error(), None);
        let SessionError::ConnectionError(ConnectionError::ApplicationClosed(close)) = err else {
            panic!("{err:?}")
        };
        let code = web_transport_proto::error_from_http3(close.error_code.into_inner())?;
        Some((code, String::from_utf8(close.reason.to_vec()).unwrap()))
    })
    .await;
    Ok(())
}
