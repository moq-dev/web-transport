use std::sync::Arc;

use bytes::{Buf, BufMut, Bytes, BytesMut};
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::{Frame, VarInt, VarIntUnexpectedEnd, MAX_FRAME_SIZE};

// CloseWebTransportSession capsule type (draft-ietf-webtrans-http3-06).
const CLOSE_WEBTRANSPORT_SESSION_TYPE: u64 = 0x2843;

/// A control message carried in DATA frames on the CONNECT stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Capsule {
    /// End the WebTransport session.
    CloseWebTransportSession {
        /// Application close code.
        code: u32,
        /// UTF-8 explanation of the close.
        reason: String,
    },
    /// A reserved capsule that exercises handling of unknown types.
    Grease {
        /// Index N in the reserved type formula `0x29 * N + 0x17`.
        num: u64,
    },
    /// An unrecognized capsule with its contents preserved.
    Unknown {
        /// Capsule type identifier.
        typ: VarInt,
        /// Raw bytes following the capsule length.
        payload: Bytes,
    },
}

impl Capsule {
    /// Decode one capsule from its type, length, and payload.
    pub fn decode<B: Buf>(buf: &mut B) -> Result<Self, CapsuleError> {
        let typ = VarInt::decode(buf)?;
        let length = VarInt::decode(buf)?;

        // Check declared length first - reject immediately if too large
        if length.into_inner() > MAX_FRAME_SIZE {
            return Err(CapsuleError::MessageTooLong);
        }

        let mut payload = buf.take(length.into_inner() as usize);

        // Then check if all declared bytes are buffered
        if payload.remaining() < payload.limit() {
            return Err(CapsuleError::UnexpectedEnd);
        }

        let typ_val = typ.into_inner();

        if let Some(num) = is_grease(typ_val) {
            payload.advance(payload.remaining());
            return Ok(Self::Grease { num });
        }

        match typ_val {
            CLOSE_WEBTRANSPORT_SESSION_TYPE => {
                if payload.remaining() < 4 {
                    return Err(CapsuleError::UnexpectedEnd);
                }

                let error_code = payload.get_u32();

                let message_len = payload.remaining();
                if message_len > MAX_FRAME_SIZE as usize {
                    return Err(CapsuleError::MessageTooLong);
                }

                let mut message_bytes = vec![0u8; message_len];
                payload.copy_to_slice(&mut message_bytes);

                let error_message =
                    String::from_utf8(message_bytes).map_err(|_| CapsuleError::InvalidUtf8)?;

                Ok(Self::CloseWebTransportSession {
                    code: error_code,
                    reason: error_message,
                })
            }
            _ => {
                let mut payload_bytes = vec![0u8; payload.remaining()];
                payload.copy_to_slice(&mut payload_bytes);
                Ok(Self::Unknown {
                    typ,
                    payload: Bytes::from(payload_bytes),
                })
            }
        }
    }

    /// Append the capsule type, length, and payload to the buffer.
    pub fn encode<B: BufMut>(&self, buf: &mut B) {
        match self {
            Self::CloseWebTransportSession {
                code: error_code,
                reason: error_message,
            } => {
                // Encode the capsule type
                VarInt::from_u64(CLOSE_WEBTRANSPORT_SESSION_TYPE)
                    .unwrap()
                    .encode(buf);

                // Calculate and encode the length
                let length = 4 + error_message.len();
                VarInt::from_u32(length as u32).encode(buf);

                // Encode the error code (32-bit)
                buf.put_u32(*error_code);

                // Encode the error message
                buf.put_slice(error_message.as_bytes());
            }
            Self::Grease { num } => {
                // Generate grease type: 0x29 * N + 0x17
                // Check for overflow
                let grease_type = num
                    .checked_mul(0x29)
                    .and_then(|v| v.checked_add(0x17))
                    .expect("grease num value would overflow u64");

                VarInt::from_u64(grease_type).unwrap().encode(buf);

                // Grease capsules have zero-length payload
                VarInt::from_u32(0).encode(buf);
            }
            Self::Unknown { typ, payload } => {
                // Encode the capsule type
                typ.encode(buf);

                // Encode the length
                VarInt::try_from(payload.len()).unwrap().encode(buf);

                // Encode the payload
                buf.put_slice(payload);
            }
        }
    }
}

// RFC 9297 Section 5.4: Capsule types of the form 0x29 * N + 0x17
// Returns Some(N) if the value is a grease type, None otherwise
fn is_grease(val: u64) -> Option<u64> {
    if val < 0x17 {
        return None;
    }
    let num = (val - 0x17) / 0x29;
    if val == 0x29 * num + 0x17 {
        Some(num)
    } else {
        None
    }
}

/// Failure reading a capsule from a buffer or CONNECT stream.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum CapsuleError {
    /// The capsule or its enclosing frame was truncated.
    #[error("unexpected end of buffer")]
    UnexpectedEnd,

    /// The close reason is not valid UTF-8.
    #[error("invalid UTF-8")]
    InvalidUtf8,

    /// The declared payload exceeds the size limit.
    #[error("message too long")]
    MessageTooLong,

    /// A variable-length integer was truncated.
    #[error("varint decode error")]
    VarInt(#[from] VarIntUnexpectedEnd),

    /// Reading the CONNECT stream failed.
    #[error("io error")]
    Io(#[source] Arc<std::io::Error>),
}

impl From<std::io::Error> for CapsuleError {
    fn from(err: std::io::Error) -> Self {
        CapsuleError::Io(Arc::new(err))
    }
}

// The size of the capsule at the front of `buf`. While its type and length are incomplete,
// a lower bound greater than `buf.len()`.
fn capsule_size(mut buf: &[u8]) -> Result<usize, CapsuleError> {
    // A varint's first byte gives its size.
    let mut header = 0;
    for _ in 0..2 {
        let Some(first) = buf.get(header) else {
            return Ok(header + 1);
        };
        header += 1 << (first >> 6);
    }
    if buf.len() < header {
        return Ok(header);
    }

    VarInt::decode(&mut buf)?;
    let length = VarInt::decode(&mut buf)?.into_inner();
    if length > MAX_FRAME_SIZE {
        return Err(CapsuleError::MessageTooLong);
    }
    Ok(header + length as usize)
}

/// Reads capsules from an HTTP/3 CONNECT stream where capsule protocol
/// data is carried inside DATA frames (RFC 9297 Section 3.2).
///
/// Handles capsules split across multiple DATA frames and multiple
/// capsules within a single DATA frame. Buffers at most one capsule, and
/// decodes it once its declared length has arrived.
pub struct Http3CapsuleReader<S> {
    stream: S,
    /// The start of the next capsule, never any byte past its end.
    buf: BytesMut,
    /// Unread bytes in the current DATA frame.
    frame: usize,
}

impl<S: AsyncRead + Unpin> Http3CapsuleReader<S> {
    /// Start reading capsules at an HTTP/3 frame boundary.
    pub fn new(stream: S) -> Self {
        Self {
            stream,
            buf: BytesMut::new(),
            frame: 0,
        }
    }

    /// Read the next capsule. Returns `Ok(None)` on clean EOF.
    ///
    /// A complete capsule too short for its type is [`CapsuleError::UnexpectedEnd`].
    pub async fn read(&mut self) -> Result<Option<Capsule>, CapsuleError> {
        loop {
            let size = capsule_size(&self.buf)?;
            if self.buf.len() == size {
                // The capsule is complete, so any error is final.
                let capsule = Capsule::decode(&mut &self.buf[..])?;
                self.buf.clear();
                return Ok(Some(capsule));
            }

            if self.frame == 0 {
                if self.next_data_frame().await? {
                    continue;
                }
                return if self.buf.is_empty() {
                    Ok(None)
                } else {
                    Err(CapsuleError::UnexpectedEnd)
                };
            }

            let len = self.frame.min(size - self.buf.len());
            self.buf.reserve(len);
            let mut limited = (&mut self.stream).take(len as u64);
            let n = limited.read_buf(&mut self.buf).await?;
            if n == 0 {
                return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
            }
            self.frame -= n;
        }
    }

    /// Advance to the payload of the next HTTP/3 DATA frame, skipping non-DATA frames.
    /// Returns `false` on EOF.
    async fn next_data_frame(&mut self) -> Result<bool, CapsuleError> {
        loop {
            let frame_type = match VarInt::read_optional(&mut self.stream).await {
                Ok(Some(v)) => Frame(v),
                Ok(None) => return Ok(false),
                Err(_) => return Err(CapsuleError::UnexpectedEnd),
            };
            let len = VarInt::read(&mut self.stream)
                .await
                .map_err(|_| CapsuleError::UnexpectedEnd)?
                .into_inner();

            if len > MAX_FRAME_SIZE {
                return Err(CapsuleError::MessageTooLong);
            }

            if frame_type != Frame::DATA {
                let mut limited = (&mut self.stream).take(len);
                let n = tokio::io::copy(&mut limited, &mut tokio::io::sink()).await?;
                if n < len {
                    return Err(CapsuleError::UnexpectedEnd);
                }
                continue;
            }

            self.frame = len as usize;
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;

    #[test]
    fn test_close_webtransport_session_decode() {
        // Test with spec-compliant type 0x2843 (encodes as 0x68 0x43)
        let mut data = Vec::new();
        VarInt::from_u64(0x2843).unwrap().encode(&mut data);
        VarInt::from_u32(8).encode(&mut data);
        data.extend_from_slice(b"\x00\x00\x01\xa4test");

        let mut buf = data.as_slice();
        let capsule = Capsule::decode(&mut buf).unwrap();

        match capsule {
            Capsule::CloseWebTransportSession {
                code: error_code,
                reason: error_message,
            } => {
                assert_eq!(error_code, 420);
                assert_eq!(error_message, "test");
            }
            _ => panic!("Expected CloseWebTransportSession"),
        }

        assert_eq!(buf.len(), 0); // All bytes consumed
    }

    #[test]
    fn test_close_webtransport_session_encode() {
        let capsule = Capsule::CloseWebTransportSession {
            code: 420,
            reason: "test".to_string(),
        };

        let mut buf = Vec::new();
        capsule.encode(&mut buf);

        // Expected format: type(0x2843 as varint = 0x68 0x43) + length(8 as varint) + error_code(420 as u32 BE) + "test"
        assert_eq!(buf, b"\x68\x43\x08\x00\x00\x01\xa4test");
    }

    #[test]
    fn test_close_webtransport_session_roundtrip() {
        let original = Capsule::CloseWebTransportSession {
            code: 12345,
            reason: "Connection closed by application".to_string(),
        };

        let mut buf = Vec::new();
        original.encode(&mut buf);

        let mut read_buf = buf.as_slice();
        let decoded = Capsule::decode(&mut read_buf).unwrap();

        assert_eq!(original, decoded);
        assert_eq!(read_buf.len(), 0); // All bytes consumed
    }

    #[test]
    fn test_empty_error_message() {
        let capsule = Capsule::CloseWebTransportSession {
            code: 0,
            reason: String::new(),
        };

        let mut buf = Vec::new();
        capsule.encode(&mut buf);

        // Type(0x2843 as varint = 0x68 0x43) + Length(4) + error_code(0)
        assert_eq!(buf, b"\x68\x43\x04\x00\x00\x00\x00");

        let mut read_buf = buf.as_slice();
        let decoded = Capsule::decode(&mut read_buf).unwrap();
        assert_eq!(capsule, decoded);
    }

    #[test]
    fn test_invalid_utf8() {
        // Create a capsule with invalid UTF-8 in the message
        let mut data = Vec::new();
        VarInt::from_u64(0x2843).unwrap().encode(&mut data); // type
        VarInt::from_u32(5).encode(&mut data); // length(5)
        data.extend_from_slice(b"\x00\x00\x00\x00"); // error_code(0)
        data.push(0xFF); // Invalid UTF-8 byte

        let mut buf = data.as_slice();
        let result = Capsule::decode(&mut buf);
        assert!(matches!(result, Err(CapsuleError::InvalidUtf8)));
    }

    #[test]
    fn test_truncated_error_code() {
        // Capsule with length indicating 3 bytes but error code needs 4
        let mut data = Vec::new();
        VarInt::from_u64(0x2843).unwrap().encode(&mut data); // type
        VarInt::from_u32(3).encode(&mut data); // length(3)
        data.extend_from_slice(b"\x00\x00\x00"); // incomplete error code

        let mut buf = data.as_slice();
        let result = Capsule::decode(&mut buf);
        assert!(matches!(result, Err(CapsuleError::UnexpectedEnd)));
    }

    #[test]
    fn test_unknown_capsule() {
        // Test handling of unknown capsule types
        let unknown_type = 0x1234u64;
        let payload_data = b"unknown payload";

        let mut data = Vec::new();
        VarInt::from_u64(unknown_type).unwrap().encode(&mut data);
        VarInt::from_u32(payload_data.len() as u32).encode(&mut data);
        data.extend_from_slice(payload_data);

        let mut buf = data.as_slice();
        let capsule = Capsule::decode(&mut buf).unwrap();

        match capsule {
            Capsule::Unknown { typ, payload } => {
                assert_eq!(typ.into_inner(), unknown_type);
                assert_eq!(payload.as_ref(), payload_data);
            }
            _ => panic!("Expected Unknown capsule"),
        }
    }

    #[test]
    fn test_unknown_capsule_roundtrip() {
        let capsule = Capsule::Unknown {
            typ: VarInt::from_u64(0x9999).unwrap(),
            payload: Bytes::from("test payload"),
        };

        let mut buf = Vec::new();
        capsule.encode(&mut buf);

        let mut read_buf = buf.as_slice();
        let decoded = Capsule::decode(&mut read_buf).unwrap();

        assert_eq!(capsule, decoded);
        assert_eq!(read_buf.len(), 0);
    }

    #[test]
    fn test_grease_capsule() {
        // Test grease formula: 0x29 * N + 0x17
        for num in [0, 1, 5, 100, 1000] {
            let capsule = Capsule::Grease { num };

            let mut buf = Vec::new();
            capsule.encode(&mut buf);

            let mut read_buf = buf.as_slice();
            let decoded = Capsule::decode(&mut read_buf).unwrap();

            assert_eq!(capsule, decoded);
            assert_eq!(read_buf.len(), 0);
        }
    }

    #[test]
    fn test_grease_values() {
        // Verify specific grease type values
        assert_eq!(is_grease(0x17), Some(0)); // N=0
        assert_eq!(is_grease(0x40), Some(1)); // N=1: 0x29 + 0x17 = 0x40
        assert_eq!(is_grease(0x69), Some(2)); // N=2: 0x29*2 + 0x17 = 0x69
        assert_eq!(is_grease(0x18), None); // Not a grease value
        assert_eq!(is_grease(0x41), None); // Not a grease value
    }

    #[test]
    #[should_panic(expected = "grease num value would overflow u64")]
    fn test_grease_overflow() {
        let capsule = Capsule::Grease { num: u64::MAX };
        let mut buf = Vec::new();
        capsule.encode(&mut buf);
    }

    fn encode_capsule(c: &Capsule) -> Vec<u8> {
        let mut buf = Vec::new();
        c.encode(&mut buf);
        buf
    }

    fn wrap_in_data_frame(payload: &[u8]) -> Vec<u8> {
        let mut frame = Vec::new();
        Frame::DATA.encode(&mut frame);
        VarInt::from_u32(payload.len() as u32).encode(&mut frame);
        frame.extend_from_slice(payload);
        frame
    }

    /// Concatenate multiple DATA-framed chunks into a single wire buffer.
    fn split_into_data_frames(capsule_bytes: &[u8], splits: &[usize]) -> Vec<u8> {
        let mut wire = Vec::new();
        let mut prev = 0;
        for &s in splits {
            wire.extend_from_slice(&wrap_in_data_frame(&capsule_bytes[prev..s]));
            prev = s;
        }
        wire.extend_from_slice(&wrap_in_data_frame(&capsule_bytes[prev..]));
        wire
    }

    fn reader_from(wire: Vec<u8>) -> Http3CapsuleReader<std::io::Cursor<Vec<u8>>> {
        Http3CapsuleReader::new(std::io::Cursor::new(wire))
    }

    #[tokio::test]
    async fn test_http3_reader_single_capsule_single_frame() {
        let capsule = Capsule::CloseWebTransportSession {
            code: 42,
            reason: "bye".into(),
        };
        let mut reader = reader_from(wrap_in_data_frame(&encode_capsule(&capsule)));
        assert_eq!(reader.read().await.unwrap().unwrap(), capsule);
        assert!(reader.read().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn test_http3_reader_capsule_split_across_frames() {
        let capsule = Capsule::CloseWebTransportSession {
            code: 100,
            reason: "split".into(),
        };
        let bytes = encode_capsule(&capsule);
        let mut reader = reader_from(split_into_data_frames(&bytes, &[bytes.len() / 2]));
        assert_eq!(reader.read().await.unwrap().unwrap(), capsule);
    }

    #[tokio::test]
    async fn test_http3_reader_capsule_split_across_three_frames() {
        let capsule = Capsule::CloseWebTransportSession {
            code: 200,
            reason: "three".into(),
        };
        let bytes = encode_capsule(&capsule);
        let mut reader = reader_from(split_into_data_frames(&bytes, &[2, 5]));
        assert_eq!(reader.read().await.unwrap().unwrap(), capsule);
    }

    #[tokio::test]
    async fn test_http3_reader_multiple_capsules_one_frame() {
        let c1 = Capsule::Grease { num: 1 };
        let c2 = Capsule::CloseWebTransportSession {
            code: 7,
            reason: "done".into(),
        };
        let mut bytes = encode_capsule(&c1);
        bytes.extend_from_slice(&encode_capsule(&c2));

        let mut reader = reader_from(wrap_in_data_frame(&bytes));
        assert_eq!(reader.read().await.unwrap().unwrap(), c1);
        assert_eq!(reader.read().await.unwrap().unwrap(), c2);
    }

    #[tokio::test]
    async fn test_http3_reader_skips_non_data_frames() {
        let capsule = Capsule::CloseWebTransportSession {
            code: 0,
            reason: String::new(),
        };
        let mut wire = Vec::new();
        // HEADERS frame before the DATA frame.
        Frame::HEADERS.encode(&mut wire);
        VarInt::from_u32(5).encode(&mut wire);
        wire.extend_from_slice(b"hello");
        wire.extend_from_slice(&wrap_in_data_frame(&encode_capsule(&capsule)));

        let mut reader = reader_from(wire);
        assert_eq!(reader.read().await.unwrap().unwrap(), capsule);
    }

    #[tokio::test]
    async fn test_http3_reader_eof_returns_none() {
        assert!(reader_from(vec![]).read().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn test_http3_reader_partial_capsule_at_eof() {
        let mut partial = Vec::new();
        VarInt::from_u64(0x2843).unwrap().encode(&mut partial);
        // Missing: length + payload

        let mut reader = reader_from(wrap_in_data_frame(&partial));
        assert!(matches!(
            reader.read().await,
            Err(CapsuleError::UnexpectedEnd)
        ));
    }

    #[tokio::test]
    async fn test_http3_reader_empty_data_frame() {
        let capsule = Capsule::CloseWebTransportSession {
            code: 1,
            reason: "ok".into(),
        };
        let mut wire = wrap_in_data_frame(&[]);
        wire.extend_from_slice(&wrap_in_data_frame(&encode_capsule(&capsule)));

        let mut reader = reader_from(wire);
        assert_eq!(reader.read().await.unwrap().unwrap(), capsule);
    }
}
