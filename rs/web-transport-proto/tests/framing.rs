use std::{
    pin::Pin,
    task::{Context, Poll},
};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use web_transport_proto::{
    http, Capsule, CapsuleError, ConnectRequest, ConnectResponse, Frame, Http3CapsuleReader,
    Setting, Settings, VarInt,
};

struct Fragmented {
    bytes: Vec<u8>,
    position: usize,
    fragment: usize,
    pending: bool,
}

impl Fragmented {
    fn new(fragment: usize) -> Self {
        Self {
            bytes: Vec::new(),
            position: 0,
            fragment,
            pending: true,
        }
    }

    fn pause(&mut self, cx: &mut Context<'_>) -> bool {
        let pending = self.pending;
        self.pending = !pending;
        if pending {
            cx.waker().wake_by_ref();
        }
        pending
    }
}

impl AsyncRead for Fragmented {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.pause(cx) {
            return Poll::Pending;
        }
        let size = self
            .fragment
            .min(buf.remaining())
            .min(self.bytes.len() - self.position);
        buf.put_slice(&self.bytes[self.position..self.position + size]);
        self.position += size;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Fragmented {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        if self.pause(cx) {
            return Poll::Pending;
        }
        let size = self.fragment.min(buf.len());
        self.bytes.extend_from_slice(&buf[..size]);
        Poll::Ready(Ok(size))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn fragmented_connect_keeps_following_capsules_unread() {
    let capsule = Capsule::CloseWebTransportSession {
        code: 42,
        reason: "done".into(),
    };
    let request = ConnectRequest::new(
        "https://example.com/path?query=1"
            .parse::<url::Url>()
            .unwrap(),
    )
    .with_protocol("moq")
    .with_header(
        http::HeaderName::from_static("x-large"),
        http::HeaderValue::from_str(&"a".repeat(4096)).unwrap(),
    );
    let response = ConnectResponse::default().with_protocol("moq");
    for fragment in [1, 7, 4096] {
        let mut stream = Fragmented::new(fragment);
        request.write(&mut stream).await.unwrap();
        let size = stream.bytes.len();
        capsule.encode(&mut stream.bytes);
        let decoded = ConnectRequest::read(&mut stream).await.unwrap();
        assert_eq!(decoded.url, request.url);
        assert_eq!(decoded.headers, request.headers);
        assert_eq!(decoded.protocols, request.protocols);
        assert_eq!(stream.position, size);
        assert_eq!(
            Capsule::decode(&mut &stream.bytes[stream.position..]).unwrap(),
            capsule
        );

        let mut stream = Fragmented::new(fragment);
        response.write(&mut stream).await.unwrap();
        let size = stream.bytes.len();
        capsule.encode(&mut stream.bytes);
        let decoded = ConnectResponse::read(&mut stream).await.unwrap();
        assert_eq!(decoded.status, response.status);
        assert_eq!(decoded.protocol, response.protocol);
        assert_eq!(stream.position, size);
        assert_eq!(
            Capsule::decode(&mut &stream.bytes[stream.position..]).unwrap(),
            capsule
        );
    }
}

#[tokio::test]
async fn settings_lengths_cover_varint_widths_and_partial_io() {
    let mut settings = Settings::default();
    for id in [0, 63, 64, 16383, 16384, 1 << 30, VarInt::MAX.into_inner()] {
        settings.insert(
            Setting(VarInt::try_from(id).unwrap()),
            VarInt::try_from(id).unwrap(),
        );
    }
    settings.enable_webtransport(4);
    for fragment in [1, 7, 4096] {
        let mut stream = Fragmented::new(fragment);
        settings.write(&mut stream).await.unwrap();
        let mut expected = Vec::new();
        settings.encode(&mut expected);
        assert_eq!(stream.bytes, expected);
        let size = stream.bytes.len();
        stream.bytes.extend_from_slice(b"next frame");
        let decoded = Settings::read(&mut stream).await.unwrap();
        for (id, value) in settings.iter().filter(|(id, _)| !id.is_grease()) {
            assert_eq!(decoded.get(id), Some(value));
        }
        assert_eq!(stream.position, size);
    }
}

fn put_data_frames(wire: &mut Vec<u8>, bytes: &[u8], size: usize) {
    for payload in bytes.chunks(size) {
        Frame::DATA.encode(wire);
        VarInt::try_from(payload.len()).unwrap().encode(wire);
        wire.extend_from_slice(payload);
    }
}

/// Largest capsule payload the reader accepts.
const MAX_PAYLOAD: u64 = 65536;

/// Reads one capsule of `length` bytes of `fill`, sent in DATA frames of `frame` bytes.
async fn check_capsule(typ: u64, length: u64, fill: u8, frame: usize) {
    let context = format!("type={typ:#x} length={length} fill={fill:#x} frame={frame}");
    let mut capsule = Vec::new();
    VarInt::try_from(typ).unwrap().encode(&mut capsule);
    VarInt::try_from(length).unwrap().encode(&mut capsule);
    if length <= MAX_PAYLOAD {
        capsule.resize(capsule.len() + length as usize, fill);
    }

    let mut stream = Fragmented::new(4096);
    put_data_frames(&mut stream.bytes, &capsule, frame);
    let end = stream.bytes.len();
    // The outcome must not depend on anything after the capsule.
    put_data_frames(&mut stream.bytes, b"next", 4);

    let result = Http3CapsuleReader::new(&mut stream).read().await;
    assert_eq!(stream.position, end, "{context}");
    match result {
        Err(CapsuleError::MessageTooLong) => assert!(length > MAX_PAYLOAD, "{context}"),
        Err(CapsuleError::UnexpectedEnd) => assert!(typ == 0x2843 && length < 4, "{context}"),
        Err(CapsuleError::InvalidUtf8) => {
            assert!(typ == 0x2843 && length > 4 && fill == 0xff, "{context}")
        }
        Ok(Some(Capsule::Grease { num })) => {
            assert!(
                typ == 0x29 * num + 0x17 && length <= MAX_PAYLOAD,
                "{context}"
            )
        }
        Ok(Some(decoded)) => {
            let mut encoded = Vec::new();
            decoded.encode(&mut encoded);
            assert!(encoded == capsule, "{context}");
        }
        other => panic!("{context}: {other:?}"),
    }
}

#[tokio::test]
async fn every_complete_capsule_is_consumed_or_refused() {
    let max = VarInt::MAX.into_inner();
    for fill in [b'a', 0xff] {
        // Every type across the known range, with every length around the fixed-size fields.
        for typ in (0..0x3000).chain([1 << 30, max]) {
            for length in 0..=8 {
                check_capsule(typ, length, fill, 4096).await;
            }
        }
        // Each kind of capsule at every varint width and limit, across DATA frame boundaries.
        for typ in [0, 0x17, 0x2843, 0x3000, 1 << 30, max] {
            for length in [
                0,
                3,
                4,
                63,
                64,
                16383,
                16384,
                MAX_PAYLOAD - 1,
                MAX_PAYLOAD,
                MAX_PAYLOAD + 1,
                1 << 32,
                max,
            ] {
                for frame in [1, 7, 4096] {
                    if frame > 1 || length <= 64 || length > MAX_PAYLOAD {
                        check_capsule(typ, length, fill, frame).await;
                    }
                }
            }
        }
    }
}

#[tokio::test]
async fn reader_takes_one_capsule_at_a_time() {
    let capsules = [
        Capsule::Unknown {
            typ: VarInt::from_u32(0x1234),
            payload: vec![1; 100].into(),
        },
        Capsule::Grease { num: 1 },
        Capsule::CloseWebTransportSession {
            code: 42,
            reason: "done".into(),
        },
    ];
    let mut bytes = Vec::new();
    let mut ends = Vec::new();
    for capsule in &capsules {
        capsule.encode(&mut bytes);
        ends.push(bytes.len());
    }
    for fragment in [1, 7, 4096] {
        // Each prefix ends on a capsule boundary inside one shared DATA frame.
        for count in 1..=capsules.len() {
            let mut stream = Fragmented::new(fragment);
            put_data_frames(&mut stream.bytes, &bytes, bytes.len());
            let header = stream.bytes.len() - bytes.len();
            let mut reader = Http3CapsuleReader::new(&mut stream);
            for capsule in &capsules[..count] {
                assert_eq!(reader.read().await.unwrap().as_ref(), Some(capsule));
            }
            assert_eq!(stream.position, header + ends[count - 1]);
        }
    }
}
