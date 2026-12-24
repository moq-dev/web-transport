use iroh::endpoint;
use n0_error::stack_error;
use tokio::try_join;

/// An error during the HTTP/3 SETTINGS frame exchange.
#[stack_error(derive, from_sources)]
#[derive(Clone)]
pub enum SettingsError {
    /// The peer's HTTP/3 settings could not be decoded.
    #[error("protocol error")]
    ProtoError(#[error(source, from, std_err)] web_transport_proto::SettingsError),

    /// The peer did not advertise WebTransport support.
    #[error("WebTransport is not supported")]
    WebTransportUnsupported,

    /// The underlying QUIC connection failed.
    #[error("connection error")]
    ConnectionError(#[error(source, from, std_err)] endpoint::ConnectionError),

    /// Reading the control stream failed.
    #[error("read error")]
    ReadError(#[error(source, from, std_err)] endpoint::ReadError),

    /// Writing the control stream failed.
    #[error("write error")]
    WriteError(#[error(source, from, std_err)] endpoint::WriteError),
}

/// Maintains the HTTP/3 control stream by holding references to the send/recv streams.
#[derive(Debug)]
pub struct Settings {
    pub(crate) peer: web_transport_proto::Settings,
    // Held only so our control stream stays open until dropped.
    pub(crate) send: endpoint::SendStream,
    // The session keeps reading this, so what the peer sends after SETTINGS is not held.
    pub(crate) recv: endpoint::RecvStream,
}

impl Settings {
    /// Establishes an HTTP/3 connection by exchanging SETTINGS frames.
    pub async fn connect(conn: &endpoint::Connection) -> Result<Self, SettingsError> {
        let recv = Self::accept(conn);
        let send = Self::open(conn);

        // Run both tasks concurrently until one errors or they both complete.
        let (send, (recv, peer)) = try_join!(send, recv)?;
        Ok(Self { peer, send, recv })
    }

    async fn accept(
        conn: &endpoint::Connection,
    ) -> Result<(endpoint::RecvStream, web_transport_proto::Settings), SettingsError> {
        let mut recv = conn.accept_uni().await?;
        let settings = web_transport_proto::Settings::read(&mut recv)
            .await
            .inspect_err(|err| {
                if matches!(err, web_transport_proto::SettingsError::InvalidWtEnabled(_)) {
                    conn.close(0x109u32.into(), b"invalid SETTINGS_WT_ENABLED");
                }
            })?;

        tracing::debug!("received SETTINGS frame: {settings:?}");

        if settings.supports_webtransport() == 0 {
            return Err(SettingsError::WebTransportUnsupported);
        }

        Ok((recv, settings))
    }

    async fn open(conn: &endpoint::Connection) -> Result<endpoint::SendStream, SettingsError> {
        let mut settings = web_transport_proto::Settings::default();
        settings.enable_webtransport(1);

        tracing::debug!("sending SETTINGS frame: {settings:?}");

        let mut send = conn.open_uni().await?;
        settings.write(&mut send).await?;

        Ok(send)
    }
}
