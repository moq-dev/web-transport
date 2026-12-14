use web_transport_noq as backend;

#[path = "../../web-transport-trait/tests/conformance/mod.rs"]
mod conformance;
#[path = "../../tests/quinn_pair.rs"]
mod quinn_pair;

#[tokio::test]
async fn async_conformance() -> anyhow::Result<()> {
    conformance::check(
        quinn_pair::pair().await?,
        web_transport_trait::Error::session_error,
    )
    .await;
    Ok(())
}
