use super::*;

// Control and request stream bytes from webtransport-go v0.12.0 Transport.Dial.
const SETTINGS: &[u8] = &[
    0, 4, 12, 6, 0x80, 0xa0, 0, 0, 0x33, 1, 0xac, 0x7c, 0xf0, 0, 1,
];
const CONNECT: &[u8] = &[
    0x01, 0x3f, 0x00, 0x00, 0x50, 0x8b, 0x08, 0x9d, 0x5c, 0x0b, 0x81, 0x70, 0xdc, 0x65, 0xe6, 0x9b,
    0x67, 0xcf, 0x51, 0x83, 0x63, 0xc2, 0x7f, 0xd7, 0x2f, 0x00, 0xb9, 0x5d, 0x87, 0x49, 0xc8, 0x7a,
    0x3f, 0x8b, 0xf0, 0x58, 0xd3, 0x60, 0xea, 0x45, 0x67, 0xb1, 0x2b, 0x4e, 0xcf, 0x5f, 0x10, 0x83,
    0x9b, 0xd9, 0xab, 0x5f, 0x50, 0x8b, 0xed, 0x69, 0x88, 0xb4, 0xc7, 0x53, 0x1e, 0xfd, 0xfa, 0xd8,
    0x67,
];

#[tokio::test]
async fn go_settings() {
    let mut sync = SETTINGS;
    let mut stream = SETTINGS;
    for peer in [
        Settings::decode(&mut sync).unwrap(),
        Settings::read(&mut stream).await.unwrap(),
    ] {
        assert_eq!(peer.supports_webtransport(), 1);
    }
}

#[tokio::test]
async fn go_connect() {
    let mut sync = CONNECT;
    let mut stream = CONNECT;
    for request in [
        ConnectRequest::decode(&mut sync).unwrap(),
        ConnectRequest::read(&mut stream).await.unwrap(),
    ] {
        assert_eq!(request.url.as_str(), "https://127.0.0.1:38453/wt");
    }
}

#[tokio::test]
async fn invalid_enabled() {
    let wire = &[0, 4, 5, 0xac, 0x7c, 0xf0, 0, 2][..];
    let mut stream = wire;
    let mut sync = wire;
    for result in [
        Settings::decode(&mut sync),
        Settings::read(&mut stream).await,
    ] {
        assert!(matches!(result, Err(SettingsError::InvalidWtEnabled(2))));
    }
}

#[tokio::test]
async fn negotiated_protocol() {
    let mut settings = Settings::default();
    settings.enable_webtransport(1);
    let mut wire = Vec::new();
    settings.encode(&mut wire);
    let mut peer = Settings::decode(&mut wire.as_slice()).unwrap();
    let id = |n| Setting(VarInt::from_u32(n));
    assert_eq!(peer[&id(0x2c7cf000)].into_inner(), 1);
    assert_eq!(peer[&id(0x14e9cd29)].into_inner(), 1);
    for key in [0x2b61, 0x2b64, 0x2b65] {
        assert!(!peer.contains_key(&id(key)));
    }
    for (value, expected) in [
        (Some(1), "webtransport-h3"),
        (Some(0), "webtransport"),
        (None, "webtransport"),
    ] {
        peer.remove(&Setting::WT_ENABLED);
        if let Some(value) = value {
            peer.insert(Setting::WT_ENABLED, VarInt::from_u32(value));
        }
        assert_eq!(peer.supports_webtransport(), 1);
        let request = ConnectRequest::new(url::Url::parse("https://example.org/").unwrap())
            .with_peer_settings(&peer);
        let mut sync = Vec::new();
        request.encode(&mut sync).unwrap();
        let mut written = Vec::new();
        request.write(&mut written).await.unwrap();
        assert_eq!(sync, written);
        let mut data = sync.as_slice();
        assert_eq!(Frame::decode(&mut data).unwrap(), Frame::HEADERS);
        assert_eq!(
            VarInt::decode(&mut data).unwrap().into_inner(),
            data.len() as u64
        );
        assert_eq!(
            qpack::Headers::decode(&mut data).unwrap().get(":protocol"),
            Some(expected)
        );
    }
}
