use futures::try_join;

use thiserror::Error;

use crate::ez;

/// An error returned when exchanging HTTP/3 SETTINGS frames.
#[derive(Error, Debug, Clone)]
pub enum SettingsError {
    /// The HTTP/3 settings could not be decoded.
    #[error("protocol error")]
    Proto(#[from] web_transport_proto::SettingsError),

    /// The peer did not advertise WebTransport support.
    #[error("WebTransport is not supported")]
    WebTransportUnsupported,

    /// The underlying QUIC connection failed.
    #[error("connection error")]
    Connection(#[from] ez::ConnectionError),

    /// The HTTP/3 control stream failed.
    #[error("stream error")]
    Stream(#[from] ez::StreamError),
}

/// HTTP/3 SETTINGS frame exchange for WebTransport support negotiation.
pub(crate) struct Settings {
    pub(crate) peer: web_transport_proto::Settings,
    // Held only so our control stream stays open until dropped.
    pub(crate) send: ez::SendStream,
    // The session keeps reading this, so what the peer sends after SETTINGS is not held.
    pub(crate) recv: ez::RecvStream,
}

impl Settings {
    /// Exchange HTTP/3 SETTINGS frames to negotiate WebTransport support.
    ///
    /// This sends and receives SETTINGS frames to ensure both sides support WebTransport.
    pub async fn connect(conn: &ez::Connection) -> Result<Self, SettingsError> {
        let recv = Self::accept(conn);
        let send = Self::open(conn);

        // Run both tasks concurrently until one errors or they both complete.
        let (send, (recv, peer)) = try_join!(send, recv)?;
        Ok(Self { peer, send, recv })
    }

    async fn accept(
        conn: &ez::Connection,
    ) -> Result<(ez::RecvStream, web_transport_proto::Settings), SettingsError> {
        let mut recv = conn.accept_uni().await?;
        let settings = web_transport_proto::Settings::read(&mut recv)
            .await
            .inspect_err(|err| {
                if matches!(err, web_transport_proto::SettingsError::InvalidWtEnabled(_)) {
                    conn.close(0x109, "invalid SETTINGS_WT_ENABLED");
                }
            })?;

        tracing::debug!("received SETTINGS frame: {settings:?}");

        if settings.supports_webtransport() == 0 {
            return Err(SettingsError::WebTransportUnsupported);
        }

        Ok((recv, settings))
    }

    async fn open(conn: &ez::Connection) -> Result<ez::SendStream, SettingsError> {
        let mut settings = web_transport_proto::Settings::default();
        settings.enable_webtransport(1);

        tracing::debug!("sending SETTINGS frame: {settings:?}");

        let mut send = conn.open_uni().await?;
        settings.write(&mut send).await?;

        Ok(send)
    }
}
