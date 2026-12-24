use super::*;
use crate::client::tests::{assert_transport, custom_transport};
use crate::DEFAULT_RECEIVE_WINDOW;

fn config(builder: ServerBuilder) -> noq::ServerConfig {
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
    builder
        .config(vec![cert.cert.der().clone()], key.into())
        .unwrap()
}

#[test]
fn builder_transport_reaches_the_config() {
    let mut expected = noq::TransportConfig::default();
    expected.receive_window(DEFAULT_RECEIVE_WINDOW.into());
    assert_transport(&config(ServerBuilder::new()).transport, &expected);

    for transport_first in [false, true] {
        let (transport, low_latency) = (custom_transport(), CongestionControl::LowLatency);
        let builder = if transport_first {
            ServerBuilder::new()
                .with_transport_config(transport)
                .with_congestion_control(low_latency)
        } else {
            ServerBuilder::new()
                .with_congestion_control(low_latency)
                .with_transport_config(transport)
        };
        assert_transport(&config(builder).transport, &custom_transport());
    }
}

/// The controller has no Debug output, so check the one a live connection uses.
#[tokio::test]
async fn congestion_control_reaches_the_connection() {
    use std::any::TypeId;

    for (algorithm, expected) in [
        (
            CongestionControl::Default,
            TypeId::of::<noq::congestion::NewReno>(),
        ),
        (
            CongestionControl::LowLatency,
            TypeId::of::<noq::congestion::Bbr3>(),
        ),
        (
            CongestionControl::Throughput,
            TypeId::of::<noq::congestion::Cubic>(),
        ),
    ] {
        let mut transport = noq::TransportConfig::default();
        transport
            .congestion_controller_factory(Arc::new(noq::congestion::NewRenoConfig::default()));
        let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
        let mut server = ServerBuilder::new()
            .with_addr("127.0.0.1:0".parse().unwrap())
            .with_congestion_control(algorithm)
            .with_transport_config(transport)
            .with_certificate(vec![cert.cert.der().clone()], key.into())
            .unwrap();
        let client = crate::ClientBuilder::new()
            .dangerous()
            .with_no_certificate_verification()
            .unwrap();
        let url: url::Url = format!("https://{}/", server.local_addr().unwrap())
            .parse()
            .unwrap();
        let (client, session) = tokio::join!(client.connect(url), async {
            server.accept().await.unwrap().ok().await.unwrap()
        });
        client.unwrap();
        let controller = session
            .congestion_state(noq::PathId::ZERO)
            .unwrap()
            .into_any();
        assert_eq!(controller.as_ref().type_id(), expected);
    }
}
