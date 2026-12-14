use futures::try_join;

use thiserror::Error;

#[derive(Error, Debug, Clone)]
pub enum SettingsError {
    #[error("quic stream was closed early")]
    UnexpectedEnd,

    #[error("protocol error: {0}")]
    ProtoError(#[from] web_transport_proto::SettingsError),

    #[error("WebTransport is not supported")]
    WebTransportUnsupported,

    #[error("connection error")]
    ConnectionError(#[from] noq::ConnectionError),

    #[error("read error")]
    ReadError(#[from] noq::ReadError),

    #[error("write error")]
    WriteError(#[from] noq::WriteError),
}

pub struct Settings {
    pub(crate) peer: web_transport_proto::Settings,
    // Held only so the control streams stay open until dropped.
    _send: noq::SendStream,
    _recv: noq::RecvStream,
}

impl Settings {
    // Establish the H3 connection.
    pub async fn connect(conn: &noq::Connection) -> Result<Self, SettingsError> {
        let recv = Self::accept(conn);
        let send = Self::open(conn);

        // Run both tasks concurrently until one errors or they both complete.
        let (send, (recv, peer)) = try_join!(send, recv)?;
        Ok(Self {
            peer,
            _send: send,
            _recv: recv,
        })
    }

    async fn accept(
        conn: &noq::Connection,
    ) -> Result<(noq::RecvStream, web_transport_proto::Settings), SettingsError> {
        let mut recv = conn.accept_uni().await?;
        let settings = web_transport_proto::Settings::read(&mut recv)
            .await
            .inspect_err(|err| {
                if matches!(err, web_transport_proto::SettingsError::InvalidWtEnabled(_)) {
                    conn.close(0x109u32.into(), b"invalid SETTINGS_WT_ENABLED");
                }
            })?;

        tracing::debug!(?settings, "received SETTINGS frame");

        if settings.supports_webtransport() == 0 {
            return Err(SettingsError::WebTransportUnsupported);
        }

        Ok((recv, settings))
    }

    async fn open(conn: &noq::Connection) -> Result<noq::SendStream, SettingsError> {
        let mut settings = web_transport_proto::Settings::default();
        settings.enable_webtransport(1);

        tracing::debug!(?settings, "sending SETTINGS frame");

        let mut send = conn.open_uni().await?;
        settings.write(&mut send).await?;

        Ok(send)
    }
}
