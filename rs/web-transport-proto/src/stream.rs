use bytes::{Buf, BufMut};

use super::{VarInt, VarIntUnexpectedEnd};

/// The type identifier at the start of an HTTP/3 unidirectional stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StreamUni(pub VarInt);

impl StreamUni {
    /// Consume the stream type identifier from the buffer.
    pub fn decode<B: Buf>(buf: &mut B) -> Result<Self, VarIntUnexpectedEnd> {
        Ok(StreamUni(VarInt::decode(buf)?))
    }

    /// Append the stream type identifier to the buffer.
    pub fn encode<B: BufMut>(&self, buf: &mut B) {
        self.0.encode(buf)
    }
}

impl StreamUni {
    /// HTTP/3 connection control stream.
    pub const CONTROL: Self = Self(VarInt::from_u32(0x00));
    /// Server-initiated HTTP push stream.
    pub const PUSH: Self = Self(VarInt::from_u32(0x01));
    /// Instructions from the QPACK encoder.
    pub const QPACK_ENCODER: Self = Self(VarInt::from_u32(0x02));
    /// Acknowledgments and cancellations from the QPACK decoder.
    pub const QPACK_DECODER: Self = Self(VarInt::from_u32(0x03));
    /// Unidirectional WebTransport data stream.
    pub const WEBTRANSPORT: Self = Self(VarInt::from_u32(0x54));
}
