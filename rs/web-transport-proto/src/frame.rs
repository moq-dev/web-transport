use bytes::{Buf, BufMut};

use crate::{VarInt, VarIntUnexpectedEnd};

/// An HTTP/3 frame type identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Frame(pub VarInt);

#[derive(Debug)]
pub(crate) enum FrameReadError {
    UnexpectedEnd,
    TooLarge(Frame),
}

impl From<VarIntUnexpectedEnd> for FrameReadError {
    fn from(_: VarIntUnexpectedEnd) -> Self {
        Self::UnexpectedEnd
    }
}

impl Frame {
    /// Read the type identifier without consuming the length or payload.
    pub fn decode<B: Buf>(buf: &mut B) -> Result<Self, VarIntUnexpectedEnd> {
        let typ = VarInt::decode(buf)?;
        Ok(Frame(typ))
    }

    /// Append only the frame type identifier.
    pub fn encode<B: BufMut>(&self, buf: &mut B) {
        self.0.encode(buf)
    }

    /// Whether this frame type is reserved for HTTP/3 greasing.
    pub fn is_grease(&self) -> bool {
        self.0.is_grease()
    }

    /// Skip grease frames and return the next type and a view limited to its payload.
    pub fn read<B: Buf>(
        buf: &mut B,
    ) -> Result<(Frame, bytes::buf::Take<&mut B>), VarIntUnexpectedEnd> {
        Self::read_bounded(buf, u64::MAX, u64::MAX).map_err(|_| VarIntUnexpectedEnd)
    }

    pub(crate) fn read_bounded<B: Buf>(
        buf: &mut B,
        headers_limit: u64,
        other_limit: u64,
    ) -> Result<(Frame, bytes::buf::Take<&mut B>), FrameReadError> {
        loop {
            let typ = Frame::decode(buf)?;
            let size = VarInt::decode(buf)?.into_inner();
            let limit = if typ == Frame::HEADERS {
                headers_limit
            } else {
                other_limit
            };
            if size > limit {
                return Err(FrameReadError::TooLarge(typ));
            }
            // A wire length cannot be narrowed until it fits the host address space.
            let size = usize::try_from(size).map_err(|_| FrameReadError::UnexpectedEnd)?;
            if buf.remaining() < size {
                return Err(FrameReadError::UnexpectedEnd);
            }
            if typ.is_grease() {
                buf.advance(size);
                continue;
            }
            return Ok((typ, buf.take(size)));
        }
    }
}

/// Maximum size of a frame payload (64 KiB).
///
/// This bounds the allocation when reading frames from an async stream,
/// preventing a malicious peer from triggering huge allocations via a
/// crafted frame-length field.
pub(crate) const MAX_FRAME_SIZE: u64 = 65536;

impl Frame {
    /// HTTP message body data.
    pub const DATA: Self = Self(VarInt::from_u32(0x00));
    /// QPACK-encoded HTTP fields.
    pub const HEADERS: Self = Self(VarInt::from_u32(0x01));
    /// HTTP/3 connection settings.
    pub const SETTINGS: Self = Self(VarInt::from_u32(0x04));
    /// Prefix identifying a bidirectional WebTransport stream.
    pub const WEBTRANSPORT: Self = Self(VarInt::from_u32(0x41));
}
