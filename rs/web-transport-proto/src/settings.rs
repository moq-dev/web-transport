use std::{
    collections::HashMap,
    fmt::Debug,
    ops::{Deref, DerefMut},
    sync::Arc,
};

use bytes::{Buf, BufMut, BytesMut};

use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::{Frame, StreamUni, VarInt, VarIntUnexpectedEnd, MAX_FRAME_SIZE};

/// An HTTP/3 setting identifier.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Setting(pub VarInt);

impl Setting {
    /// Decode a setting identifier without consuming its value.
    pub fn decode<B: Buf>(buf: &mut B) -> Result<Self, VarIntUnexpectedEnd> {
        Ok(Setting(VarInt::decode(buf)?))
    }

    /// Append only the setting identifier.
    pub fn encode<B: BufMut>(&self, buf: &mut B) {
        self.0.encode(buf)
    }

    /// Whether [RFC 9114 §7.2.4.1](https://datatracker.ietf.org/doc/html/rfc9114#section-7.2.4.1)
    /// reserves this identifier for HTTP/3 greasing.
    pub fn is_grease(&self) -> bool {
        self.0.is_grease()
    }
}

impl Debug for Setting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Setting::QPACK_MAX_TABLE_CAPACITY => write!(f, "QPACK_MAX_TABLE_CAPACITY"),
            Setting::MAX_FIELD_SECTION_SIZE => write!(f, "MAX_FIELD_SECTION_SIZE"),
            Setting::QPACK_BLOCKED_STREAMS => write!(f, "QPACK_BLOCKED_STREAMS"),
            Setting::ENABLE_CONNECT_PROTOCOL => write!(f, "ENABLE_CONNECT_PROTOCOL"),
            Setting::ENABLE_DATAGRAM => write!(f, "ENABLE_DATAGRAM"),
            Setting::ENABLE_DATAGRAM_DEPRECATED => write!(f, "ENABLE_DATAGRAM_DEPRECATED"),
            Setting::WEBTRANSPORT_ENABLE_DEPRECATED => write!(f, "WEBTRANSPORT_ENABLE_DEPRECATED"),
            Setting::WEBTRANSPORT_MAX_SESSIONS_DEPRECATED => {
                write!(f, "WEBTRANSPORT_MAX_SESSIONS_DEPRECATED")
            }
            Setting::WEBTRANSPORT_MAX_SESSIONS => write!(f, "WEBTRANSPORT_MAX_SESSIONS"),
            Setting::WT_ENABLED => write!(f, "WT_ENABLED"),
            Setting::WT_MAX_SESSIONS => write!(f, "WT_MAX_SESSIONS"),
            x if x.is_grease() => write!(f, "GREASE SETTING [{:x?}]", x.0.into_inner()),
            x => write!(f, "UNKNOWN_SETTING [{:x?}]", x.0.into_inner()),
        }
    }
}

impl Setting {
    /// Maximum dynamic QPACK table capacity in bytes.
    pub const QPACK_MAX_TABLE_CAPACITY: Self = Self(VarInt::from_u32(0x1));
    /// Maximum uncompressed field section size in bytes.
    pub const MAX_FIELD_SECTION_SIZE: Self = Self(VarInt::from_u32(0x6));
    /// Maximum streams that may block on QPACK instructions.
    pub const QPACK_BLOCKED_STREAMS: Self = Self(VarInt::from_u32(0x7));
    /// Support for extended CONNECT.
    pub const ENABLE_CONNECT_PROTOCOL: Self = Self(VarInt::from_u32(0x8));
    /// Support for HTTP datagrams.
    pub const ENABLE_DATAGRAM: Self = Self(VarInt::from_u32(0x33));
    /// Legacy HTTP datagram support identifier.
    pub const ENABLE_DATAGRAM_DEPRECATED: Self = Self(VarInt::from_u32(0xFFD277));
    /// WebTransport support flag used before draft 06.
    pub const WEBTRANSPORT_ENABLE_DEPRECATED: Self = Self(VarInt::from_u32(0x2b603742));
    /// WebTransport session limit used before draft 06.
    pub const WEBTRANSPORT_MAX_SESSIONS_DEPRECATED: Self = Self(VarInt::from_u32(0x2b603743));
    /// Legacy WebTransport session limit.
    pub const WEBTRANSPORT_MAX_SESSIONS: Self = Self(VarInt::from_u32(0xc671706a));
    /// WebTransport session limit from draft 14.
    pub const WT_MAX_SESSIONS: Self = Self(VarInt::from_u32(0x14e9cd29));
    /// WebTransport support flag introduced in draft 15.
    pub const WT_ENABLED: Self = Self(VarInt::from_u32(0x2c7cf000));
}

/// Failure processing SETTINGS on the HTTP/3 control stream.
#[derive(Error, Debug, Clone)]
#[non_exhaustive]
pub enum SettingsError {
    /// The input ended before the SETTINGS frame was complete.
    #[error("unexpected end of input")]
    UnexpectedEnd,

    /// The stream did not start with the control stream type.
    #[error("unexpected stream type {0:?}")]
    UnexpectedStreamType(StreamUni),

    /// The first non-grease frame was not SETTINGS.
    #[error("unexpected frame {0:?}")]
    UnexpectedFrame(Frame),

    /// The payload ended partway through a setting identifier or value.
    #[error("invalid size")]
    InvalidSize,

    /// A control stream frame exceeded the size limit.
    #[error("frame too large")]
    FrameTooLarge,

    /// SETTINGS_WT_ENABLED was neither zero nor one.
    #[error("invalid SETTINGS_WT_ENABLED: {0}")]
    InvalidWtEnabled(u64),

    /// Reading or writing the control stream failed.
    #[error("io error")]
    Io(#[source] Arc<std::io::Error>),
}

impl From<std::io::Error> for SettingsError {
    fn from(err: std::io::Error) -> Self {
        SettingsError::Io(Arc::new(err))
    }
}

/// HTTP/3 settings indexed by identifier.
#[derive(Default, Debug)]
pub struct Settings(HashMap<Setting, VarInt>);

impl Settings {
    /// Decode a control stream prefix and its initial SETTINGS frame.
    pub fn decode<B: Buf>(buf: &mut B) -> Result<Self, SettingsError> {
        let typ = StreamUni::decode(buf).map_err(|_| SettingsError::UnexpectedEnd)?;
        if typ != StreamUni::CONTROL {
            return Err(SettingsError::UnexpectedStreamType(typ));
        }

        let (typ, data) =
            Frame::read_bounded(buf, MAX_FRAME_SIZE, MAX_FRAME_SIZE).map_err(|err| match err {
                crate::frame::FrameReadError::UnexpectedEnd => SettingsError::UnexpectedEnd,
                crate::frame::FrameReadError::TooLarge(_) => SettingsError::FrameTooLarge,
            })?;
        if typ != Frame::SETTINGS {
            return Err(SettingsError::UnexpectedFrame(typ));
        }

        Self::decode_payload(data)
    }

    fn decode_payload(mut data: impl Buf) -> Result<Self, SettingsError> {
        let mut settings = Settings::default();
        while data.has_remaining() {
            // These return a different error because retrying won't help.
            let id = Setting::decode(&mut data).map_err(|_| SettingsError::InvalidSize)?;
            let value = VarInt::decode(&mut data).map_err(|_| SettingsError::InvalidSize)?;
            if id == Setting::WT_ENABLED && value.into_inner() > 1 {
                return Err(SettingsError::InvalidWtEnabled(value.into_inner()));
            }
            if !id.is_grease() {
                settings.0.insert(id, value);
            }
        }

        Ok(settings)
    }

    /// Read settings from a stream, consuming only the exact bytes of the stream type + frame.
    pub async fn read<S: AsyncRead + Unpin>(stream: &mut S) -> Result<Self, SettingsError> {
        let typ = StreamUni(
            VarInt::read(stream)
                .await
                .map_err(|_| SettingsError::UnexpectedEnd)?,
        );
        if typ != StreamUni::CONTROL {
            return Err(SettingsError::UnexpectedStreamType(typ));
        }

        loop {
            let frame_typ = Frame(
                VarInt::read(stream)
                    .await
                    .map_err(|_| SettingsError::UnexpectedEnd)?,
            );
            let size = VarInt::read(stream)
                .await
                .map_err(|_| SettingsError::UnexpectedEnd)?;

            let size = size.into_inner();
            if size > MAX_FRAME_SIZE {
                return Err(SettingsError::FrameTooLarge);
            }

            let mut payload = stream.take(size);

            if frame_typ.is_grease() {
                let n = tokio::io::copy(&mut payload, &mut tokio::io::sink()).await?;
                if n < size {
                    return Err(SettingsError::UnexpectedEnd);
                }
                continue;
            }

            let mut buf = Vec::with_capacity(size as usize);
            payload.read_to_end(&mut buf).await?;

            if buf.len() < size as usize {
                return Err(SettingsError::UnexpectedEnd);
            }

            if frame_typ != Frame::SETTINGS {
                return Err(SettingsError::UnexpectedFrame(frame_typ));
            }

            return Self::decode_payload(buf.as_slice());
        }
    }

    /// Append the control stream type and SETTINGS frame.
    pub fn encode<B: BufMut>(&self, buf: &mut B) {
        self.encode_frame(self.payload_size(), buf);
    }

    fn payload_size(&self) -> VarInt {
        let size: usize = self
            .0
            .iter()
            .map(|(id, value)| id.0.size() + value.size())
            .sum();
        VarInt::try_from(size).expect("settings size fits a varint")
    }

    fn encode_frame<B: BufMut>(&self, size: VarInt, buf: &mut B) {
        StreamUni::CONTROL.encode(buf);
        Frame::SETTINGS.encode(buf);
        size.encode(buf);
        for (id, value) in &self.0 {
            id.encode(buf);
            value.encode(buf);
        }
    }

    /// Write the control stream type and SETTINGS frame to the stream.
    pub async fn write<S: AsyncWrite + Unpin>(&self, stream: &mut S) -> Result<(), SettingsError> {
        let size = self.payload_size();
        let capacity = StreamUni::CONTROL.0.size()
            + Frame::SETTINGS.0.size()
            + size.size()
            + size.into_inner() as usize;
        let mut buf = BytesMut::with_capacity(capacity);
        self.encode_frame(size, &mut buf);
        stream.write_all_buf(&mut buf).await?;
        Ok(())
    }

    /// Advertise WebTransport and its prerequisites across supported draft versions.
    pub fn enable_webtransport(&mut self, max_sessions: u32) {
        let max = VarInt::from_u32(max_sessions);

        self.insert(
            Setting::MAX_FIELD_SECTION_SIZE,
            VarInt::from_u32(crate::MAX_FIELD_SECTION_SIZE as u32),
        );
        self.insert(Setting::ENABLE_CONNECT_PROTOCOL, VarInt::from_u32(1));
        self.insert(Setting::ENABLE_DATAGRAM, VarInt::from_u32(1));
        self.insert(Setting::ENABLE_DATAGRAM_DEPRECATED, VarInt::from_u32(1));
        self.insert(Setting::WEBTRANSPORT_MAX_SESSIONS, max);

        self.insert(Setting::WT_MAX_SESSIONS, max);
        self.insert(
            Setting::WT_ENABLED,
            VarInt::from_u32(u32::from(max_sessions != 0)),
        );

        self.insert(Setting::WEBTRANSPORT_MAX_SESSIONS_DEPRECATED, max);
        self.insert(Setting::WEBTRANSPORT_ENABLE_DEPRECATED, VarInt::from_u32(1));
    }

    pub(crate) fn wt_enabled(&self) -> bool {
        self.get(&Setting::WT_ENABLED) == Some(&VarInt::from_u32(1))
    }

    /// Return the advertised session limit, or zero if WebTransport is unsupported.
    pub fn supports_webtransport(&self) -> u64 {
        // Sent by Chrome 114.0.5735.198 (July 19, 2023)
        // Setting(1): 65536,              // qpack_max_table_capacity
        // Setting(6): 16384,              // max_field_section_size
        // Setting(7): 100,                // qpack_blocked_streams
        // Setting(51): 1,                 // enable_datagram
        // Setting(16765559): 1            // enable_datagram_deprecated
        // Setting(727725890): 1,          // webtransport_max_sessions_deprecated
        // Setting(4445614305): 454654587, // grease

        // NOTE: The presence of ENABLE_WEBTRANSPORT implies ENABLE_CONNECT is supported.

        let datagram = self
            .get(&Setting::ENABLE_DATAGRAM)
            .or(self.get(&Setting::ENABLE_DATAGRAM_DEPRECATED))
            .map(|v| v.into_inner());

        if datagram != Some(1) {
            return 0;
        }

        // Draft 15 replaces the session limit with a boolean. Preserve larger
        // explicit limits for callers that also negotiate a legacy draft.
        let limit = self
            .get(&Setting::WT_MAX_SESSIONS)
            .or_else(|| self.get(&Setting::WEBTRANSPORT_MAX_SESSIONS));
        if self.wt_enabled() {
            return limit.map_or(1, |max| max.into_inner().max(1));
        }
        if let Some(max) = limit {
            return max.into_inner();
        }

        let enabled = self
            .get(&Setting::WEBTRANSPORT_ENABLE_DEPRECATED)
            .map(|v| v.into_inner());
        if enabled != Some(1) {
            return 0;
        }

        // Only the server is allowed to set this one, so if it's None we assume it's 1.
        self.get(&Setting::WEBTRANSPORT_MAX_SESSIONS_DEPRECATED)
            .map(|v| v.into_inner())
            .unwrap_or(1)
    }
}

impl Deref for Settings {
    type Target = HashMap<Setting, VarInt>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Settings {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn encode_settings(settings: &Settings) -> Vec<u8> {
        let mut buf = BytesMut::new();
        settings.encode(&mut buf);
        buf.to_vec()
    }

    #[test]
    fn webtransport_advertises_enforced_field_section_size() {
        let mut settings = Settings::default();
        settings.enable_webtransport(4);
        let decoded = Settings::decode(&mut encode_settings(&settings).as_slice()).unwrap();
        assert_eq!(
            decoded
                .get(&Setting::MAX_FIELD_SECTION_SIZE)
                .map(|size| size.into_inner()),
            Some(crate::MAX_FIELD_SECTION_SIZE)
        );
    }

    #[test]
    fn sync_settings_reject_declared_size_before_payload_arrives() {
        for size in [MAX_FRAME_SIZE + 1, (1_u64 << 32) + 2] {
            let mut wire = Vec::new();
            StreamUni::CONTROL.encode(&mut wire);
            Frame::SETTINGS.encode(&mut wire);
            VarInt::try_from(size).unwrap().encode(&mut wire);
            assert!(matches!(
                Settings::decode(&mut wire.as_slice()),
                Err(SettingsError::FrameTooLarge)
            ));
        }
    }

    #[tokio::test]
    async fn settings_skip_large_and_repeated_grease_without_recursion() {
        let mut settings = Settings::default();
        settings.enable_webtransport(1);
        let encoded = encode_settings(&settings);
        let mut frame = encoded.as_slice();
        StreamUni::decode(&mut frame).unwrap();
        let mut wire = Vec::new();
        StreamUni::CONTROL.encode(&mut wire);
        Frame(VarInt::from_u32(0x21)).encode(&mut wire);
        VarInt::from_u32(MAX_FRAME_SIZE as u32).encode(&mut wire);
        wire.resize(wire.len() + MAX_FRAME_SIZE as usize, 0);
        for _ in 0..10_000 {
            Frame(VarInt::from_u32(0x21)).encode(&mut wire);
            VarInt::from_u32(0).encode(&mut wire);
        }
        wire.extend_from_slice(frame);
        assert_eq!(
            Settings::decode(&mut wire.as_slice())
                .unwrap()
                .supports_webtransport(),
            1
        );
        assert_eq!(
            Settings::read(&mut Cursor::new(wire))
                .await
                .unwrap()
                .supports_webtransport(),
            1
        );
    }

    #[tokio::test]
    async fn read_exact_consumption() {
        let mut settings = Settings::default();
        settings.enable_webtransport(1);

        let mut wire = encode_settings(&settings);
        let trailing = b"trailing";
        wire.extend_from_slice(trailing);

        let mut cursor = Cursor::new(wire);
        let decoded = Settings::read(&mut cursor).await.unwrap();
        assert_eq!(decoded.supports_webtransport(), 1);

        let pos = cursor.position() as usize;
        let remaining = &cursor.into_inner()[pos..];
        assert_eq!(remaining, trailing);
    }

    #[tokio::test]
    async fn read_roundtrip() {
        let mut settings = Settings::default();
        settings.enable_webtransport(4);

        let wire = encode_settings(&settings);
        let mut cursor = Cursor::new(wire);
        let decoded = Settings::read(&mut cursor).await.unwrap();
        assert_eq!(decoded.supports_webtransport(), 4);
    }

    #[tokio::test]
    async fn read_empty_stream() {
        let mut cursor = Cursor::new(Vec::<u8>::new());
        let err = Settings::read(&mut cursor).await.unwrap_err();
        assert!(matches!(err, SettingsError::UnexpectedEnd));
    }

    #[tokio::test]
    async fn read_wrong_stream_type() {
        let mut wire = Vec::new();
        StreamUni::PUSH.encode(&mut wire); // Wrong stream type

        let mut cursor = Cursor::new(wire);
        let err = Settings::read(&mut cursor).await.unwrap_err();
        assert!(matches!(err, SettingsError::UnexpectedStreamType(_)));
    }

    #[tokio::test]
    async fn read_wrong_frame_type() {
        let mut wire = Vec::new();
        StreamUni::CONTROL.encode(&mut wire);
        Frame::HEADERS.encode(&mut wire); // Wrong frame type
        VarInt::from_u32(0).encode(&mut wire);

        let mut cursor = Cursor::new(wire);
        let err = Settings::read(&mut cursor).await.unwrap_err();
        assert!(
            matches!(err, SettingsError::UnexpectedFrame(f) if f == Frame::HEADERS),
            "expected UnexpectedFrame(HEADERS), got {err:?}"
        );
    }

    #[tokio::test]
    async fn read_rejects_frame_too_large() {
        let mut wire = Vec::new();
        StreamUni::CONTROL.encode(&mut wire);
        Frame::SETTINGS.encode(&mut wire);
        VarInt::from_u32(128 * 1024).encode(&mut wire); // > 64 KiB

        let mut cursor = Cursor::new(wire);
        let err = Settings::read(&mut cursor).await.unwrap_err();
        assert!(
            matches!(err, SettingsError::FrameTooLarge),
            "expected FrameTooLarge, got {err:?}"
        );
    }

    #[tokio::test]
    async fn read_skips_grease_frame() {
        let mut settings = Settings::default();
        settings.enable_webtransport(1);

        // Build: CONTROL stream type + GREASE frame + SETTINGS frame
        let mut wire = Vec::new();
        StreamUni::CONTROL.encode(&mut wire);

        // Insert a GREASE frame (type 0x21 is the first GREASE value)
        VarInt::from_u32(0x21).encode(&mut wire);
        VarInt::from_u32(4).encode(&mut wire);
        wire.extend_from_slice(b"junk");

        // Now the real SETTINGS frame (without the stream type prefix, since we already wrote it)
        Frame::SETTINGS.encode(&mut wire);
        let mut tmp = Vec::new();
        for (id, value) in settings.iter() {
            id.encode(&mut tmp);
            value.encode(&mut tmp);
        }
        VarInt::from_u32(tmp.len() as u32).encode(&mut wire);
        wire.extend_from_slice(&tmp);

        let mut cursor = Cursor::new(wire);
        let decoded = Settings::read(&mut cursor).await.unwrap();
        assert_eq!(decoded.supports_webtransport(), 1);
    }

    #[tokio::test]
    async fn read_truncated_payload() {
        let mut wire = Vec::new();
        StreamUni::CONTROL.encode(&mut wire);
        Frame::SETTINGS.encode(&mut wire);
        VarInt::from_u32(100).encode(&mut wire); // claims 100 bytes
        wire.extend_from_slice(b"short"); // only 5 bytes

        let mut cursor = Cursor::new(wire);
        let err = Settings::read(&mut cursor).await.unwrap_err();
        assert!(matches!(err, SettingsError::UnexpectedEnd));
    }

    #[tokio::test]
    async fn read_truncated_grease() {
        let mut wire = Vec::new();
        StreamUni::CONTROL.encode(&mut wire);
        VarInt::from_u32(0x21).encode(&mut wire); // GREASE frame type
        VarInt::from_u32(50).encode(&mut wire); // claims 50 bytes
        wire.extend_from_slice(b"ab"); // only 2 bytes

        let mut cursor = Cursor::new(wire);
        let err = Settings::read(&mut cursor).await.unwrap_err();
        assert!(matches!(err, SettingsError::UnexpectedEnd));
    }
}
