//! A generic WebTransport interface.
//!
//! The underlying implementation switches based on the platform:
//!  - native: [web-transport-quinn](https://docs.rs/web-transport-quinn/latest)
//!  - web: [web-transport-wasm](https://docs.rs/web-transport-wasm/latest)
//!
//! On native servers, convert a [Quinn session](https://docs.rs/web-transport-quinn/latest/web_transport_quinn/struct.Session.html)
//! with [`Session::from`]. The browser backend supports clients only.
//!
//! # Platform-specific client setup
//!
//! Configure native-only options before converting a
//! [native client](https://docs.rs/web-transport-quinn/latest/web_transport_quinn/struct.Client.html)
//! into [`Client`].
//! The connection and application code can then use the platform router on both targets:
//!
//! ```no_run
//! fn client() -> Result<web_transport::Client, web_transport::Error> {
//!     #[cfg(not(target_arch = "wasm32"))]
//!     {
//!         // For trusted development networks only: this disables server authentication.
//!         let native = web_transport::quinn::ClientBuilder::new()
//!             .dangerous()
//!             .with_no_certificate_verification()?;
//!         Ok(web_transport::Client::from(native).with_protocols(["example"]))
//!     }
//!     #[cfg(target_arch = "wasm32")]
//!     {
//!         web_transport::ClientBuilder::new()
//!             .with_protocols(["example"])
//!             .with_system_roots()
//!     }
//! }
//!
//! async fn connect(url: url::Url) -> Result<web_transport::Session, web_transport::Error> {
//!     client()?.connect(url).await
//! }
//! ```
//!
//! Browsers always authenticate the server. Use [`ClientBuilder::with_system_roots`]
//! for browser-managed trust or [`ClientBuilder::with_server_certificate_hashes`]
//! for certificate pinning subject to the browser's certificate restrictions.
//! On native targets, `with_system_roots` verifies with the operating system's
//! trust store.

#![warn(missing_docs)]

#[cfg(not(target_arch = "wasm32"))]
#[path = "quinn.rs"]
mod quic;

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
#[path = "wasm.rs"]
mod quic;

// The browser backend would build for WASI but needs a browser at runtime.
#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
compile_error!("web-transport has no WASI backend");

pub use quic::*;

// Compile the README examples as doctests so they track the API.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
