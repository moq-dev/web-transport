use super::*;
use std::io::Cursor;

async fn decode_target(authority: &str, path: &str) -> [Result<ConnectRequest, ConnectError>; 2] {
    // Supply the pseudo-headers directly so no URL parser normalizes the test inputs.
    let mut fields = qpack::Headers::default();
    fields.append(":method", "CONNECT");
    fields.append(":scheme", "https");
    fields.append(":authority", authority);
    fields.append(":path", path);
    fields.append(":protocol", "webtransport");
    let mut wire = Vec::new();
    HeadersFrame::new(fields).unwrap().encode(&mut wire);
    let decoded = ConnectRequest::decode(&mut wire.as_slice());
    let read = ConnectRequest::read(&mut Cursor::new(wire)).await;
    [decoded, read]
}

#[tokio::test]
async fn rejects_invalid_authority() {
    for authority in [
        "",
        ":443",
        "example.com:bad",
        "example.com/other",
        "example.com?query",
        "example.com#fragment",
        r"example.com\other",
        "user:pass@example.com",
        "user@example.com",
        "ex ample.com",
        "ex\tample.com",
    ] {
        for result in decode_target(authority, "/path").await {
            assert!(
                matches!(result, Err(ConnectError::WrongAuthority)),
                "{authority:?}: {result:?}"
            );
        }
    }
}

#[tokio::test]
async fn rejects_invalid_path() {
    for path in [
        "",
        "@evil.com/path",
        ".evil.com/path",
        "relative",
        "*",
        "?query",
        "/path#fragment",
        "/path?q=1#fragment",
        "/two words",
        "/?q=a\tb",
        "/a\u{a0}b",
        "/<invalid>",
    ] {
        for result in decode_target("example.com", path).await {
            assert!(
                matches!(result, Err(ConnectError::WrongPath)),
                "{path:?}: {result:?}"
            );
        }
    }
}

#[tokio::test]
async fn preserves_authority_and_path_boundaries() {
    for authority in [
        "example.com",
        "example.com:8443",
        "[::1]",
        "[2001:db8::1]:4443",
    ] {
        for path in [
            "/",
            "/@user?q=%23&x=a%20b",
            "//other.example/path?next=/a?b",
        ] {
            for result in decode_target(authority, path).await {
                let url = result.unwrap().url;
                assert_eq!(url.authority(), authority);
                assert_eq!(&url[Position::BeforePath..], path);
                assert!(url.fragment().is_none());
            }
        }
    }
}

#[tokio::test]
async fn empty_port_uses_https_default() {
    for host in ["example.com", "[::1]"] {
        for result in decode_target(&format!("{host}:"), "/path?q=1").await {
            assert_eq!(
                result.unwrap().url.as_str(),
                format!("https://{host}/path?q=1")
            );
        }
    }
}
